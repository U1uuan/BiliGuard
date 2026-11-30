package main

import (
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"strconv"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/skip2/go-qrcode"
)

type endpoint func(http.ResponseWriter, *http.Request) error

func send(w http.ResponseWriter, v any) error {
	return json.NewEncoder(w).Encode(v)
}
func decode(w http.ResponseWriter, r *http.Request, v any) error {
	if !strings.HasPrefix(r.Header.Get("Content-Type"), "application/json") {
		return errors.New("请求须使用 JSON")
	}
	d := json.NewDecoder(http.MaxBytesReader(w, r.Body, 128<<10))
	d.DisallowUnknownFields()
	if d.Decode(v) != nil || d.Decode(new(any)) != io.EOF {
		return errors.New("请求格式无效")
	}
	return nil
}
func (a *app) handler(host string, static http.Handler) http.Handler {
	mux := http.NewServeMux()
	bind := func(pattern string, f endpoint) {
		mux.HandleFunc(pattern, func(w http.ResponseWriter, r *http.Request) {
			w.Header().Set("Content-Type", "application/json; charset=utf-8")
			w.Header().Set("Cache-Control", "no-store")
			if err := f(w, r); err != nil {
				w.WriteHeader(http.StatusBadRequest)
				_ = send(w, map[string]string{"error": err.Error()})
			}
		})
	}
	mux.HandleFunc("GET /api/scan/events", a.events)
	bind("POST /api/scans/ranking", func(w http.ResponseWriter, r *http.Request) error {
		var req struct {
			Enabled *bool `json:"enabled"`
			Region  *int  `json:"region"`
		}
		if err := decode(w, r, &req); err != nil {
			return err
		}
		if req.Enabled == nil {
			return errors.New("请指定是否启用热门榜扫描")
		}
		if err := a.setRankingRegion(r.Context(), *req.Enabled, req.Region); err != nil {
			return err
		}
		return send(w, true)
	})
	bind("GET /api/dashboard", a.dashboard)
	bind("GET /api/scans/tracking", a.tracking)
	bind("POST /api/scans/tracking", a.tracking)
	bind("GET /api/dynamics", func(w http.ResponseWriter, r *http.Request) error {
		ids, err := importAccountIDs(r.URL.Query().Get("uploader"))
		if err != nil || len(ids) != 1 {
			return errors.New("请输入一个 UP 主 UID 或主页地址")
		}
		items, next, err := a.searchDynamics(r.Context(), ids[0], r.URL.Query().Get("cursor"))
		if err != nil {
			return err
		}
		return send(w, map[string]any{"items": items, "next": next})
	})
	bind("GET /api/list/{view}", a.list)
	bind("GET /api/selection/{view}", a.accountSelection)
	bind("POST /api/selection/{view}", a.importSelection)
	bind("GET /api/scans/completed", a.completedScans)
	bind("POST /api/scan/bulk/{op}", func(w http.ResponseWriter, r *http.Request) error {
		count, err := a.bulkScanTasks(r.Context(), r.PathValue("op"))
		if err != nil {
			return err
		}
		return send(w, count)
	})
	bind("POST /api/service/stop", func(w http.ResponseWriter, r *http.Request) error {
		if a.stop == nil {
			return errors.New("当前运行方式不支持通过网页停止服务")
		}
		if err := send(w, true); err != nil {
			return err
		}
		if f, ok := w.(http.Flusher); ok {
			f.Flush()
		}
		a.stop()
		return nil
	})
	bind("GET /api/detections/reasons", a.detectionReasons)
	bind("GET /api/detections/engine", a.detectorSettings)
	bind("POST /api/detections/engine", a.updateDetector)
	bind("GET /api/detections/comment/{id}", a.debugStoredComment)
	bind("GET /api/detections/recheck", a.viewRecheck)
	bind("POST /api/detections/recheck", a.beginRecheck)
	bind("POST /api/detections/recheck/{id}/step", a.stepRecheck)
	bind("POST /api/detections/recheck/{id}/apply", a.applyRecheck)
	mux.Handle("GET /licenses/", http.StripPrefix("/licenses/", http.FileServerFS(detectionLicenses)))
	bind("POST /api/detections/debug", a.debugRules)
	bind("POST /api/detections/annotations", a.annotateDetection)
	bind("GET /api/detections/annotations", a.exportAnnotations)
	bind("POST /api/detections/model-check", a.modelCheck)
	bind("POST /api/detections/models", a.modelList)
	bind("POST /api/scans/speed", func(w http.ResponseWriter, r *http.Request) error {
		var req struct {
			Key string `json:"key"`
		}
		if err := decode(w, r, &req); err != nil {
			return err
		}
		speed, err := a.setScanSpeed(r.Context(), req.Key)
		if err != nil {
			return err
		}
		return send(w, speed)
	})
	bind("GET /api/videos", func(w http.ResponseWriter, r *http.Request) error {
		q := strings.TrimSpace(r.URL.Query().Get("q"))
		if utf8.RuneCountInString(q) > 1000 {
			return errors.New("搜索词过长")
		}
		page, _ := strconv.Atoi(r.URL.Query().Get("page"))
		var uploader int64
		if raw := r.URL.Query().Get("uploader"); raw != "" {
			ids, e := importAccountIDs(raw)
			if e != nil || len(ids) != 1 {
				return errors.New("请输入一个 UP 主 UID 或主页地址")
			}
			uploader = ids[0]
		}
		rows, pages, e := a.searchPage(r.Context(), q, min(1000, max(1, page)), uploader)
		if e != nil {
			return e
		}
		w.Header().Set("X-Total-Pages", strconv.Itoa(pages))
		return send(w, rows)
	})
	bind("POST /api/scans", func(w http.ResponseWriter, r *http.Request) error {
		var v []video
		if e := decode(w, r, &v); e != nil {
			return e
		}
		if len(v) == 0 || len(v) > 50 {
			return errors.New("每次可添加 1 至 50 个视频")
		}
		if e := a.queue(r.Context(), v); e != nil {
			return e
		}
		return send(w, true)
	})
	bind("POST /api/scans/{id}/{operation}", func(w http.ResponseWriter, r *http.Request) error {
		id, e := strconv.ParseInt(r.PathValue("id"), 10, 64)
		op := r.PathValue("operation")
		if e != nil || id <= 0 || op != "pause" && op != "resume" && op != "remove" && op != "rescan" {
			return errors.New("任务操作无效")
		}
		if e = a.updateScanTask(r.Context(), id, op); e != nil {
			return e
		}
		return send(w, true)
	})
	bind("POST /api/login/qr", func(w http.ResponseWriter, r *http.Request) error {
		url, e := a.newQR(r.Context())
		if e != nil {
			return e
		}
		img, e := qrcode.Encode(url, qrcode.Medium, 256)
		if e != nil {
			return errors.New("生成二维码图片失败")
		}
		return send(w, map[string]any{"image": img})
	})
	bind("POST /api/login/poll", func(w http.ResponseWriter, r *http.Request) error {
		v, e := a.pollQR(r.Context())
		if e != nil {
			return e
		}
		return send(w, v)
	})
	bind("POST /api/logout", func(w http.ResponseWriter, r *http.Request) error {
		a.accounts.Lock()
		defer a.accounts.Unlock()
		if e := a.tx(r.Context(), func(tx *sql.Tx) error {
			if _, e := tx.Exec("DELETE FROM account_sessions"); e != nil {
				return e
			}
			if _, e := tx.Exec("UPDATE settings SET value='0' WHERE key='automatic'"); e != nil {
				return e
			}
			return audit(tx, "退出本地登录", "已删除本地会话")
		}); e != nil {
			return e
		}
		a.qr = challenge{}
		a.authEpoch.Add(1)
		a.expired.Store(false)
		a.autoArmed.Store(false)
		a.cookieError.Store(nil)
		a.setFollowError("")
		return send(w, true)
	})
	bind("POST /api/sync/{kind}", func(w http.ResponseWriter, r *http.Request) error {
		var e error
		switch r.PathValue("kind") {
		case "follow":
			e = a.syncFollow(r.Context(), true)
		case "black":
			e = a.syncBlack(r.Context())
		default:
			return errors.New("未知同步操作")
		}
		if e != nil {
			return e
		}
		return send(w, true)
	})
	bind("POST /api/relationships", a.relationships)
	bind("POST /api/blacklist/retention", a.setBlacklistRetention)
	bind("POST /api/protection", a.protection)
	bind("POST /api/protection/import", a.importManualWhitelist)
	bind("POST /api/candidates/review", a.reviewCandidate)
	bind("POST /api/protection/batch", a.removeUnblockProtections)
	bind("POST /api/protection/names", a.protectionNames)
	bind("POST /api/settings", a.settings)
	bind("GET /api/backups", a.listBackups)
	bind("GET /api/backups/{name}", a.downloadBackup)
	bind("POST /api/backup", func(w http.ResponseWriter, r *http.Request) error {
		if e := a.backup(); e != nil {
			return e
		}
		return send(w, true)
	})
	mux.Handle("/", static)
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if !localHost(r.Host, host) {
			http.Error(w, "Host 无效", http.StatusForbidden)
			return
		}
		w.Header().Set("X-Content-Type-Options", "nosniff")
		w.Header().Set("Referrer-Policy", "no-referrer")
		w.Header().Set("Content-Security-Policy", "default-src 'self'; img-src 'self' data: https://*.hdslb.com https://*.biliimg.com; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; style-src 'self'")
		if r.Method != "GET" && r.Method != "HEAD" {
			origin := r.Header.Get("Origin")
			if r.Header.Get("X-BiliGuard") != "1" || origin != "" && origin != "http://"+r.Host {
				http.Error(w, "跨站操作已拒绝", http.StatusForbidden)
				return
			}
		}
		mux.ServeHTTP(w, r)
	})
}
func (a *app) dashboard(w http.ResponseWriter, r *http.Request) error {
	n, _, err := a.session()
	if err != nil {
		return err
	}
	n.Logged = n.Logged && !a.expired.Load()
	if n.Logged {
		a.wakeFollow()
	}
	state := a.followStatus(n.MID)
	var candidates, detected, blocked, failures, queued, running, manual int
	err = a.reader.QueryRowContext(r.Context(), `SELECT (SELECT count(*) FROM blacklist_candidates c WHERE `+pendingCandidateFilter+`),
 (SELECT count(*) FROM users), (SELECT count(*) FROM remote_blacklist WHERE owner=?),
 (SELECT count(*) FROM account_actions WHERE owner=? AND status IN ('failed','unknown','pending')),
 (SELECT count(*) FROM scan_tasks WHERE status='queued'),
 (SELECT count(*) FROM scan_tasks WHERE status='running'),
 (SELECT count(*) FROM manual_whitelist WHERE owner=?)`, append(candidateFilterArgs(n.MID), n.MID, n.MID, n.MID)...).Scan(&candidates, &detected, &blocked, &failures, &queued, &running, &manual)
	if err != nil {
		return err
	}
	var bytes int64
	for _, file := range []string{"biliguard.db", "biliguard.db-wal"} {
		if f, e := os.Stat(filepath.Join(a.dir, file)); e == nil {
			bytes += f.Size()
		}
	}
	var mem runtime.MemStats
	runtime.ReadMemStats(&mem)
	a.resourceMu.Lock()
	if elapsed := time.Since(a.cpuSampled); elapsed >= time.Second {
		current := processCPU()
		a.cpuPercent = 100 * float64(max(0, current-a.cpuTime)) / float64(elapsed)
		a.cpuTime = current
		a.cpuSampled = time.Now()
	}
	cpu := a.cpuPercent
	a.resourceMu.Unlock()
	account := map[string]any{"mid": num(n.MID), "name": n.Name, "face": n.Face, "logged": n.Logged, "expired": a.expired.Load()}
	if status := a.cookieError.Load(); status != nil {
		account["cookie_error"] = *status
	}
	settings := map[string]int{"sync_minutes": a.syncMinutes(), "interval_ms": a.integer("interval_ms", 800), "workers": a.integer("workers", 2), "unfollow_hours": a.integer("unfollow_hours", 24), "automatic": 0}
	settings["rotate_blacklist"] = a.integer(blackRotationKey(n.MID), 0)
	if a.autoArmed.Load() {
		settings["automatic"] = 1
	}
	ranking, err := a.rankingStatus()
	if err != nil {
		return err
	}
	var scanAlert string
	if err = a.db.QueryRow("SELECT coalesce((SELECT value FROM settings WHERE key='scan_alert'),'')").Scan(&scanAlert); err != nil {
		return err
	}
	return send(w, map[string]any{"account": account, "follow": state, "whitelist": state.Count, "manual": manual, "candidates": candidates, "detected": detected, "blocked": blocked, "black_synced": a.integer(blackSyncKey(n.MID), 0), "failures": failures, "queued": queued, "running": running, "cpu": cpu, "memory": mem.Sys, "db_size": bytes, "settings": settings, "ranking": ranking, "scan_alert": scanAlert,
		"scan_speed": currentSpeed(settings["workers"], settings["interval_ms"]), "scan_speeds": scanSpeeds})
}
func (a *app) events(w http.ResponseWriter, r *http.Request) {
	f, ok := w.(http.Flusher)
	if !ok {
		http.Error(w, "SSE 不可用", 500)
		return
	}
	w.Header().Set("Content-Type", "text/event-stream")
	w.Header().Set("Cache-Control", "no-store")
	timer := time.NewTicker(2 * time.Second)
	defer timer.Stop()
	last := ""
	for {
		rows, err := a.scanRows()
		if err != nil {
			a.logError(err)
			return
		}
		payload, err := json.Marshal(rows)
		if err != nil {
			return
		}
		_ = http.NewResponseController(w).SetWriteDeadline(time.Now().Add(5 * time.Second))
		if string(payload) != last {
			if _, err = fmt.Fprintf(w, "data: %s\n\n", payload); err != nil {
				return
			}
			last = string(payload)
		} else if _, err = fmt.Fprint(w, ": pulse\n\n"); err != nil {
			return
		}
		f.Flush()
		select {
		case <-r.Context().Done():
			return
		case <-timer.C:
		}
	}
}

func (a *app) completedScans(w http.ResponseWriter, r *http.Request) error {
	page, _ := strconv.Atoi(r.URL.Query().Get("page"))
	offset := min(max(page, 0), 100000) * 50
	return a.sendList(w, r, scanRowsQuery+` WHERE t.status='done'`, "updated DESC,id DESC", nil, offset)
}

const pendingCandidateFilter = `c.active=1 AND c.mid<>? AND NOT EXISTS(
 SELECT 1 FROM remote_blacklist b WHERE b.owner=? AND b.mid=c.mid)
 AND NOT EXISTS(SELECT 1 FROM follow_whitelist f WHERE f.owner=? AND f.mid=c.mid)
 AND NOT EXISTS(SELECT 1 FROM manual_whitelist m WHERE m.owner=? AND m.mid=c.mid)
 AND NOT EXISTS(SELECT 1 FROM unblock_protection p WHERE p.owner=? AND p.mid=c.mid AND p.until>?)
 AND NOT EXISTS(SELECT 1 FROM candidate_reviews r WHERE r.owner=? AND r.mid=c.mid)`

func candidateFilterArgs(owner int64) []any {
	return []any{owner, owner, owner, owner, owner, now(), owner}
}

const blackEvidenceRows = `SELECT CAST(b.mid AS TEXT) mid,b.name,b.face,b.since,v.bvid,c.body,d.reason,CAST(c.rpid AS TEXT) rpid,r.mid IS NOT NULL retained
 FROM remote_blacklist b LEFT JOIN comments c ON c.rpid=(SELECT cc.rpid FROM comments cc JOIN detection_results dd USING(rpid) WHERE cc.mid=b.mid AND dd.class IN ('AI_CONFIRMED','AI_LIKELY') ORDER BY dd.detected DESC,cc.rpid DESC LIMIT 1)
 LEFT JOIN detection_results d ON d.rpid=c.rpid LEFT JOIN videos v ON v.aid=c.aid
 LEFT JOIN blacklist_retention r ON r.owner=b.owner AND r.mid=b.mid
 WHERE b.owner=? AND (?=0 OR r.mid IS NOT NULL)`

const protectionRows = `SELECT CAST(p.mid AS TEXT) mid,
 coalesce(nullif(trim(u.name),''),nullif(trim(f.name),''),nullif(trim(b.name),''),'') name,p.kind,p.until
 FROM unblock_protection p LEFT JOIN users u USING(mid)
 LEFT JOIN follow_whitelist f ON f.owner=p.owner AND f.mid=p.mid
 LEFT JOIN remote_blacklist b ON b.owner=p.owner AND b.mid=p.mid
 WHERE p.owner=? AND p.until>?`

func (a *app) accountSelection(w http.ResponseWriter, r *http.Request) error {
	n, _, err := a.session()
	if err != nil {
		return err
	}
	if !n.Logged {
		return errors.New("请先登录")
	}
	if owner := r.URL.Query().Get("owner"); owner != "" && owner != num(n.MID) {
		return errors.New("登录账号已变更，请重新选择名单")
	}
	var query string
	var args []any
	order := "CAST(mid AS INTEGER)"
	searchable := []string{"mid", "name"}
	switch r.PathValue("view") {
	case "candidates":
		query = `SELECT CAST(c.mid AS TEXT) mid,u.name,coalesce(p.signature,'') AS signature,c.detected
 FROM blacklist_candidates c JOIN users u USING(mid) LEFT JOIN user_profiles p USING(mid)
 WHERE ` + pendingCandidateFilter
		args = candidateFilterArgs(n.MID)
		searchable = append(searchable, "signature")
		order = "detected DESC," + order
	case "black":
		query = blackEvidenceRows
		args = []any{n.MID, r.URL.Query().Get("retained") == "1"}
		searchable = append(searchable, "bvid", "body", "reason")
		order = "since DESC," + order
	case "protection":
		query = protectionRows + " AND p.kind='unblock'"
		args = []any{n.MID, now()}
	default:
		return errors.New("不支持全选该列表")
	}
	query = "SELECT mid FROM (" + query + ")"
	query, args = listSearch(r, query, args, searchable)
	rows, err := a.db.QueryContext(r.Context(), query+" ORDER BY "+order, args...)
	if err != nil {
		return err
	}
	defer rows.Close()
	ids := []string{}
	for rows.Next() {
		var id string
		if err = rows.Scan(&id); err != nil {
			return err
		}
		ids = append(ids, id)
	}
	if err = rows.Err(); err != nil {
		return err
	}
	return send(w, ids)
}

func (a *app) list(w http.ResponseWriter, r *http.Request) error {
	n, _, err := a.session()
	if err != nil {
		return err
	}
	owner := n.MID
	page, _ := strconv.Atoi(r.URL.Query().Get("page"))
	offset := min(max(page, 0), 100000) * 50
	mid, _ := strconv.ParseInt(r.URL.Query().Get("mid"), 10, 64)
	var query string
	var order, columns string
	var args []any
	switch r.PathValue("view") {
	case "detections":
		return a.detections(w, r, owner, mid, offset)
	case "candidates":
		query = `SELECT CAST(c.mid AS TEXT) mid,u.name,u.face,c.detected,
 (SELECT count(*) FROM comments co JOIN detection_results d USING(rpid) JOIN detection_meta m USING(rpid) WHERE co.mid=c.mid AND d.class='AI_LIKELY' AND m.version=(SELECT max(id) FROM detection_versions)) hits,
 (SELECT count(DISTINCT co.aid) FROM comments co JOIN detection_results d USING(rpid) JOIN detection_meta m USING(rpid) WHERE co.mid=c.mid AND d.class='AI_LIKELY' AND m.version=(SELECT max(id) FROM detection_versions)) videos,
 (SELECT max(m.score) FROM comments co JOIN detection_meta m USING(rpid) WHERE co.mid=c.mid AND m.version=(SELECT max(id) FROM detection_versions)) score,
 (SELECT CAST(co.rpid AS TEXT) FROM comments co JOIN detection_meta m USING(rpid)
 JOIN detection_results d USING(rpid) WHERE co.mid=c.mid AND m.version=(SELECT max(id) FROM detection_versions)
 AND d.class IN ('AI_LIKELY','AI_CONFIRMED') ORDER BY m.score DESC,d.detected DESC,co.rpid DESC LIMIT 1) review_rpid,
 p.signature,dp.level,dp.verify,dp.vip,coalesce(review.kind,'') review
 FROM blacklist_candidates c JOIN users u USING(mid) LEFT JOIN user_profiles p USING(mid)
 LEFT JOIN detection_profiles dp USING(mid) LEFT JOIN candidate_reviews review ON review.owner=? AND review.mid=c.mid WHERE `
		args = []any{owner}
		if r.URL.Query().Get("reviewed") == "1" {
			query += "review.mid IS NOT NULL"
		} else {
			query += pendingCandidateFilter
			args = append(args, candidateFilterArgs(owner)...)
		}
		order, columns = "detected DESC,mid", "mid name signature review"
		if r.URL.Query().Get("sort") == "score" {
			order = "score DESC,detected DESC,mid"
		}
	case "black":
		query = blackEvidenceRows
		args = []any{owner, r.URL.Query().Get("retained") == "1"}
		order, columns = "since DESC,mid", "mid name bvid body reason"
		if r.URL.Query().Get("sort") == "oldest" {
			order = "since<=0,since,mid"
		}
	case "follow":
		query = "SELECT CAST(mid AS TEXT) mid,name,face,followed,synced FROM follow_whitelist WHERE owner=?"
		args = []any{owner}
		order, columns = "followed DESC,mid", "mid name"
	case "manual":
		query = "SELECT CAST(m.mid AS TEXT) mid,coalesce(u.name,'') name,m.note,m.created FROM manual_whitelist m LEFT JOIN users u USING(mid) WHERE m.owner=?"
		args = []any{owner}
		order, columns = "created DESC,mid", "mid name note"
	case "protection":
		query = protectionRows
		args = []any{owner, now()}
		order, columns = "until,mid", "mid name kind"
	case "logs":
		query = "SELECT id,action,detail,time FROM operation_logs"
		order, columns = "id DESC", "action detail"
	case "actions":
		query = "SELECT a.id,CAST(a.mid AS TEXT) mid,coalesce(u.name,'') name,a.action,a.status,a.detail,a.time,a.auto FROM account_actions a LEFT JOIN users u USING(mid) WHERE a.owner=?"
		args = []any{owner}
		order, columns = "id DESC", "mid name action status detail"
	default:
		return errors.New("未知页面")
	}
	query, args = listSearch(r, "SELECT * FROM ("+query+")", args, strings.Fields(columns))
	return a.sendList(w, r, query, order, args, offset)
}
func (a *app) relationships(w http.ResponseWriter, r *http.Request) error {
	var req struct {
		MIDs    []string `json:"mids"`
		Owner   string   `json:"owner"`
		Action  string   `json:"action"`
		Confirm bool     `json:"confirm"`
		Protect bool     `json:"protect"`
	}
	if e := decode(w, r, &req); e != nil {
		return e
	}
	if len(req.MIDs) == 0 || len(req.MIDs) > 50 || !req.Confirm || req.Action != "block" && req.Action != "unblock" {
		return errors.New("需要确认操作，每批最多 50 个账号")
	}
	ids := make([]int64, 0, len(req.MIDs))
	for _, s := range req.MIDs {
		id, e := strconv.ParseInt(s, 10, 64)
		if e != nil || id <= 0 {
			return errors.New("MID 无效")
		}
		if !slices.Contains(ids, id) {
			ids = append(ids, id)
		}
	}
	n, _, err := a.session()
	if err != nil {
		return err
	}
	if !n.Logged {
		return errors.New("请先登录")
	}
	if req.Owner != "" && req.Owner != num(n.MID) {
		return errors.New("登录账号已变更，请重新选择名单")
	}
	results := []actionResult{}
	for _, id := range ids {
		if r.Context().Err() != nil {
			break
		}
		result := a.changeRelation(r.Context(), n.MID, id, req.Action, req.Protect, false)
		results = append(results, result)
		if result.stopBatch {
			w.Header().Set("X-BiliGuard-Batch-Stopped", "1")
			break
		}
	}
	return send(w, results)
}
func (a *app) protection(w http.ResponseWriter, r *http.Request) error {
	var req struct {
		MID   string `json:"mid"`
		Kind  string `json:"kind"`
		Add   bool   `json:"add"`
		Note  string `json:"note"`
		Owner string `json:"owner"`
	}
	if e := decode(w, r, &req); e != nil {
		return e
	}
	mid, e := strconv.ParseInt(req.MID, 10, 64)
	if e != nil || mid <= 0 || len(req.Note) > 1000 {
		return errors.New("保护账号信息无效")
	}
	a.accounts.Lock()
	defer a.accounts.Unlock()
	n, _, err := a.session()
	if err != nil {
		return err
	}
	if !n.Logged {
		return errors.New("请先登录")
	}
	if req.Owner != "" && req.Owner != num(n.MID) {
		return errors.New("登录账号已变更")
	}
	err = a.tx(r.Context(), func(tx *sql.Tx) error {
		var err error
		switch req.Kind {
		case "manual":
			if req.Add {
				_, err = tx.Exec("INSERT OR REPLACE INTO manual_whitelist VALUES(?,?,?,?)", n.MID, mid, req.Note, now())
			} else {
				_, err = tx.Exec("DELETE FROM manual_whitelist WHERE owner=? AND mid=?", n.MID, mid)
			}
		case "unfollow", "unblock":
			if req.Add {
				return errors.New("该保护来源由同步或取消拉黑生成")
			}
			_, err = tx.Exec("DELETE FROM unblock_protection WHERE owner=? AND mid=? AND kind=?", n.MID, mid, req.Kind)
		default:
			return errors.New("保护类型无效")
		}
		if err != nil {
			return err
		}
		return audit(tx, "修改账号保护", fmt.Sprintf("账号 %d，%s，添加 %t", mid, req.Kind, req.Add))
	})
	if err != nil {
		return err
	}
	return send(w, true)
}
func (a *app) settings(w http.ResponseWriter, r *http.Request) error {
	var req struct {
		Sync         int    `json:"sync_minutes"`
		Interval     int    `json:"interval_ms"`
		Workers      int    `json:"workers"`
		Cooldown     int    `json:"unfollow_hours"`
		Automatic    int    `json:"automatic"`
		RiskAccepted bool   `json:"risk_accepted"`
		Rotation     *int   `json:"rotate_blacklist"`
		Owner        string `json:"owner"`
	}
	if e := decode(w, r, &req); e != nil {
		return e
	}
	if req.Sync < 1 || req.Sync > 1440 || req.Interval < 500 || req.Interval > 10000 || req.Workers < 1 || req.Workers > 4 || req.Cooldown < 1 || req.Cooldown > 720 || req.Automatic < 0 || req.Automatic > 1 {
		return errors.New("设置超出有效范围")
	}
	a.accounts.Lock()
	defer a.accounts.Unlock()
	previousSync := a.syncMinutes()
	var owner int64
	if req.Automatic == 1 || req.Rotation != nil {
		n, _, err := a.session()
		owner = n.MID
		if err != nil || !n.Logged || a.expired.Load() || (req.Owner != "" && req.Owner != num(owner)) {
			return errors.New("请确认当前登录账号后再保存")
		}
		if req.Automatic == 1 && (!a.followStatus(owner).Complete || !req.RiskAccepted) {
			return errors.New("启用自动模式需要完整关注快照和明确确认竞态风险")
		}
	}
	if req.Rotation != nil && *req.Rotation != 0 && *req.Rotation != 1 {
		return errors.New("黑名单自动腾位设置无效")
	}
	err := a.tx(r.Context(), func(tx *sql.Tx) error {
		for k, v := range map[string]int{"sync_minutes": req.Sync, "interval_ms": req.Interval, "workers": req.Workers, "unfollow_hours": req.Cooldown, "automatic": req.Automatic} {
			if _, e := tx.Exec("INSERT OR REPLACE INTO settings VALUES(?,?)", k, strconv.Itoa(v)); e != nil {
				return e
			}
		}
		if req.Rotation != nil {
			if _, e := tx.Exec("INSERT OR REPLACE INTO settings VALUES(?,?)", blackRotationKey(owner), strconv.Itoa(*req.Rotation)); e != nil {
				return e
			}
			if e := audit(tx, "设置黑名单自动腾位", fmt.Sprintf("账号 %d，启用=%d", owner, *req.Rotation)); e != nil {
				return e
			}
		}
		return audit(tx, "保存设置", fmt.Sprintf("自动拉黑=%d；扫描并发=%d", req.Automatic, req.Workers))
	})
	if err != nil {
		return err
	}
	a.autoArmed.Store(req.Automatic == 1)
	if req.Sync != previousSync && a.followFailures == 0 {
		if !a.nextFollow.IsZero() {
			a.nextFollow = a.nextFollow.Add(time.Duration(req.Sync-previousSync) * time.Minute)
		}
		a.wakeFollow()
	}
	return send(w, true)
}
