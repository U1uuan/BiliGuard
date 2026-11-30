package main

import (
	"context"
	"embed"
	"errors"
	"flag"
	"fmt"
	"io/fs"
	"log"
	"net"
	"net/http"
	"os"
	"os/signal"
	"path/filepath"
	"strings"
	"sync"
	"sync/atomic"
	"time"
)

//go:embed all:web/dist
var front embed.FS

type app struct {
	*store
	b              *bili
	accounts       sync.Mutex
	expired        atomic.Bool
	authEpoch      atomic.Uint64
	autoArmed      atomic.Bool
	followError    atomic.Pointer[string]
	cookieError    atomic.Pointer[string]
	followFailures int
	nextFollow     time.Time
	followWake     chan struct{}
	qr             challenge
	tasks          sync.Mutex
	active         map[int64]context.CancelFunc
	jobs           sync.WaitGroup
	resourceMu     sync.Mutex
	modelMu        sync.Mutex
	cpuTime        time.Duration
	cpuSampled     time.Time
	cpuPercent     float64
	stop           context.CancelFunc
}

func newApp(s *store, b *bili) *app {
	return &app{store: s, b: b, active: make(map[int64]context.CancelFunc), followWake: make(chan struct{}, 1), cpuTime: processCPU(), cpuSampled: time.Now()}
}
func (a *app) logError(err error) { log.Printf("BiliGuard: %v", err) }
func (a *app) setFollowError(value string) {
	if value == "" {
		a.followError.Store(nil)
		return
	}
	a.followError.Store(&value)
}
func (a *app) wakeFollow() {
	select {
	case a.followWake <- struct{}{}:
	default:
	}
}
func (a *app) run(ctx context.Context) *sync.WaitGroup {
	wg := &sync.WaitGroup{}
	start := func(work func()) {
		wg.Add(1)
		go func() { defer wg.Done(); work() }()
	}
	start(func() { a.runAvatarChecks(ctx) })
	start(func() { a.runSessionRefresh(ctx) })
	start(func() {
		tick := time.NewTicker(250 * time.Millisecond)
		defer tick.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case <-tick.C:
				var id int64
				err := a.db.QueryRowContext(ctx, "SELECT id FROM detection_runs WHERE status='running' ORDER BY id DESC LIMIT 1").Scan(&id)
				if err != nil {
					continue
				}
				if err := a.previewBatch(ctx, id); err != nil && ctx.Err() == nil {
					a.logError(err)
					_, _ = a.db.ExecContext(ctx, "UPDATE detection_runs SET status='failed' WHERE id=? AND status='running'", id)
				}
			}
		}
	})
	start(func() {
		tick := time.NewTicker(30 * time.Second)
		defer tick.Stop()
		a.wakeFollow()
		for {
			select {
			case <-ctx.Done():
				return
			case <-a.followWake:
			case <-tick.C:
			}
			if n, _, err := a.session(); err == nil && n.Logged {
				_ = a.syncFollow(ctx, false)
			}
		}
	})
	start(func() {
		tick := time.NewTicker(500 * time.Millisecond)
		defer tick.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case <-tick.C:
				a.dispatch(ctx)
			}
		}
	})
	start(func() {
		tick := time.NewTicker(10 * time.Second)
		defer tick.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case <-tick.C:
				a.autoOne(ctx)
			}
		}
	})
	start(func() {
		tick := time.NewTicker(5 * time.Second)
		defer tick.Stop()
		for {
			if err := a.pollTracking(ctx); err != nil && ctx.Err() == nil {
				a.logError(err)
			}
			if err := a.pollRanking(ctx); err != nil && ctx.Err() == nil {
				a.logError(err)
			}
			select {
			case <-ctx.Done():
				return
			case <-tick.C:
			}
		}
	})
	start(func() {
		tick := time.NewTicker(time.Hour)
		defer tick.Stop()
		for {
			if err := a.maintain(ctx); err != nil && ctx.Err() == nil {
				a.logError(err)
			}
			select {
			case <-ctx.Done():
				return
			case <-tick.C:
			}
		}
	})
	return wg
}
func (a *app) autoOne(ctx context.Context) {
	n, _, err := a.session()
	if err != nil || !n.Logged || a.expired.Load() || !a.autoArmed.Load() || !a.followStatus(n.MID).Complete {
		return
	}
	var mid int64
	err = a.db.QueryRow(`SELECT c.mid FROM blacklist_candidates c WHERE c.active=1 AND c.mid<>?
 AND EXISTS(SELECT 1 FROM comments co JOIN detection_results d USING(rpid) JOIN detection_meta dm USING(rpid)
 WHERE co.mid=c.mid AND d.class IN ('AI_CONFIRMED','AI_LIKELY') AND dm.version=(SELECT max(id) FROM detection_versions))
 AND NOT EXISTS(SELECT 1 FROM remote_blacklist WHERE owner=? AND mid=c.mid)
 AND NOT EXISTS(SELECT 1 FROM follow_whitelist WHERE owner=? AND mid=c.mid)
 AND NOT EXISTS(SELECT 1 FROM manual_whitelist WHERE owner=? AND mid=c.mid)
 AND NOT EXISTS(SELECT 1 FROM unblock_protection WHERE owner=? AND mid=c.mid AND until>?)
 AND NOT EXISTS(SELECT 1 FROM candidate_reviews WHERE owner=? AND mid=c.mid)
 AND NOT EXISTS(SELECT 1 FROM account_actions WHERE owner=? AND mid=c.mid
  AND (action='block' OR action='unblock' AND auto=1 AND status='verified'))
 ORDER BY c.detected,c.mid LIMIT 1`, n.MID, n.MID, n.MID, n.MID, n.MID, now(), n.MID, n.MID).Scan(&mid)
	if err == nil {
		a.changeRelation(ctx, n.MID, mid, "block", false, true)
	}
}

func main() {
	if err := runMain(); err != nil {
		log.Fatal(err)
	}
}
func runMain() error {
	addr := flag.String("listen", "127.0.0.1:8765", "本机监听地址")
	dir := flag.String("data", "data", "数据目录")
	flag.Parse()
	host, _, err := net.SplitHostPort(*addr)
	if err != nil || net.ParseIP(host) == nil || !net.ParseIP(host).IsLoopback() {
		return errors.New("仅允许监听本机回环 IP，如 127.0.0.1:8765")
	}
	static, err := fs.Sub(front, "web/dist")
	if err != nil {
		return err
	}
	if _, err = fs.Stat(static, "index.html"); err != nil {
		return errors.New("前端资源未打包，请先运行 npm run build")
	}
	listener, err := net.Listen("tcp", *addr)
	if err != nil {
		return err
	}
	defer listener.Close()
	if err = os.MkdirAll(*dir, 0700); err != nil {
		return err
	}
	lock, err := os.OpenFile(filepath.Join(*dir, "instance.lock"), os.O_CREATE|os.O_RDWR, 0600)
	if err != nil {
		return err
	}
	defer lock.Close()
	if err = lockData(lock); err != nil {
		return fmt.Errorf("数据目录正在使用或无法独占：%w", err)
	}
	s, err := openStore(*dir)
	if err != nil {
		return err
	}
	defer s.db.Close()
	defer s.reader.Close()
	a := newApp(s, newBili())
	if n, _, e := a.session(); e == nil && n.Logged {
		a.setFollowError("程序重启，正在重新校验完整关注名单")
	}
	ctx, cancel := signal.NotifyContext(context.Background(), os.Interrupt)
	defer cancel()
	a.stop = cancel
	server := &http.Server{Handler: a.handler(listener.Addr().String(), http.FileServerFS(static)), ReadHeaderTimeout: 5 * time.Second, ReadTimeout: 20 * time.Second, IdleTimeout: 45 * time.Second, MaxHeaderBytes: 32 << 10, BaseContext: func(net.Listener) context.Context { return ctx }}
	bg := a.run(ctx)
	stopped := make(chan error, 1)
	go func() { stopped <- server.Serve(listener) }()
	log.Printf("BiliGuard http://%s", listener.Addr())
	select {
	case <-ctx.Done():
	case err = <-stopped:
	}
	cancel()
	shutdown, finish := context.WithTimeout(context.Background(), 35*time.Second)
	defer finish()
	_ = server.Shutdown(shutdown)
	bg.Wait()
	a.jobs.Wait()
	if err != nil && !errors.Is(err, http.ErrServerClosed) {
		return fmt.Errorf("网站服务退出：%w", err)
	}
	return nil
}
func localHost(requested, actual string) bool {
	if strings.EqualFold(requested, actual) {
		return true
	}
	_, port, _ := net.SplitHostPort(actual)
	return strings.EqualFold(requested, "localhost:"+port)
}
