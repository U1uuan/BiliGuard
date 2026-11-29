package main

import (
	"context"
	"database/sql"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"strings"
	"testing"
	"time"
)

type mockEndpoint func(http.ResponseWriter, *http.Request)

func (m mockEndpoint) RoundTrip(r *http.Request) (*http.Response, error) {
	w := httptest.NewRecorder()
	m(w, r)
	if w.Code == http.StatusBadGateway {
		return nil, context.DeadlineExceeded
	}
	if r.Context().Err() != nil {
		return nil, r.Context().Err()
	}
	return w.Result(), nil
}

func fakeApp(t *testing.T, h http.HandlerFunc) *app {
	t.Helper()
	s, err := openStore(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { s.db.Close() })
	b := newBili()
	b.http.Transport = mockEndpoint(h)
	a := newApp(s, b)
	mustExec(t, s.db, "INSERT INTO settings VALUES('interval_ms','0')")
	if err = s.saveSession(context.Background(), nav{MID: 1, Name: "test"}, credential{Session: "mock-secret", CSRF: "mock-csrf", UID: "1"}); err != nil {
		t.Fatal(err)
	}
	return a
}
func mustExec(t *testing.T, e executor, q string, args ...any) {
	t.Helper()
	if _, err := e.Exec(q, args...); err != nil {
		t.Fatal(err)
	}
}
func payload(w http.ResponseWriter, code int, data any) {
	_ = json.NewEncoder(w).Encode(map[string]any{"code": code, "data": data})
}
func mockNav(w http.ResponseWriter) {
	payload(w, 0, map[string]any{"mid": 1, "isLogin": true, "uname": "test", "wbi_img": map[string]string{"img_url": "https://example.test/" + strings.Repeat("a", 32) + ".png", "sub_url": "https://example.test/" + strings.Repeat("b", 32) + ".png"}})
}
func assertCount(t *testing.T, a *app, q string, want int) {
	t.Helper()
	var n int
	if err := a.db.QueryRow(q).Scan(&n); err != nil || n != want {
		t.Fatalf("%s = %d, want %d, err=%v", q, n, want, err)
	}
}
func TestFollowPaginationAndFailClosed(t *testing.T) {
	for _, failure := range []string{"missing", "duplicate", "changed", "expired", "badJSON", "dbRollback"} {
		t.Run(failure, func(t *testing.T) {
			ctx := context.Background()
			entries := []profile{}
			for i := int64(2); i <= 53; i++ {
				entries = append(entries, profile{MID: i, Name: "test", Since: 123})
			}
			mode := ""
			var statCalls, writes, secondPages int
			a := fakeApp(t, func(w http.ResponseWriter, r *http.Request) {
				switch r.URL.Path {
				case "/x/web-interface/nav":
					if mode == "expired" {
						payload(w, -101, nil)
					} else {
						mockNav(w)
					}
				case "/x/relation/stat":
					statCalls++
					count := len(entries)
					if mode == "changed" && statCalls%2 == 0 {
						count++
					}
					payload(w, 0, map[string]int{"following": count})
				case "/x/relation/followings":
					items := entries[:50]
					if r.URL.Query().Get("pn") == "2" {
						secondPages++
						items = entries[50:]
						switch mode {
						case "missing":
							items = nil
						case "duplicate":
							items = []profile{entries[0], entries[51]}
						case "badJSON":
							_, _ = fmt.Fprint(w, `{"code":0,"data":{"total":52}}`)
							return
						}
					}
					payload(w, 0, map[string]any{"total": len(entries), "list": items})
				case "/x/relation/modify":
					writes++
					payload(w, 0, nil)
				default:
					t.Errorf("unexpected request %s", r.URL.Path)
					payload(w, -400, nil)
				}
			})
			if err := a.syncFollow(ctx, true); err != nil {
				t.Fatal(err)
			}
			if state := a.followStatus(1); !state.Complete || state.Count != 52 || secondPages != 1 {
				t.Fatal(state, secondPages)
			}
			if got := a.changeRelation(ctx, 1, 2, "block", false, false); got.Status != "rejected" {
				t.Fatal(got)
			}
			entries = entries[1:]
			entries = append(entries, profile{MID: 54})
			if err := a.syncFollow(ctx, true); err != nil {
				t.Fatal(err)
			}
			assertCount(t, a, "SELECT count(*) FROM follow_whitelist WHERE mid=54", 1)
			assertCount(t, a, "SELECT count(*) FROM unblock_protection WHERE mid=2 AND kind='unfollow' AND until > unixepoch()+86000", 1)
			mode = failure
			if failure == "dbRollback" {
				mustExec(t, a.db, `CREATE TRIGGER break_snapshot BEFORE INSERT ON follow_whitelist BEGIN SELECT RAISE(ABORT, 'mock failure'); END`)
			}
			a.autoArmed.Store(true)
			mustExec(t, a.db, "UPDATE settings SET value='1' WHERE key='automatic'")
			if err := a.syncFollow(ctx, true); err == nil {
				t.Fatal("accepted broken snapshot")
			}
			if state := a.followStatus(1); state.Complete || state.Status != "failed" || state.Count != 52 || state.Last == 0 {
				t.Fatal(state)
			}
			if a.autoArmed.Load() {
				t.Fatal("unsafe automatic mode")
			}
			assertCount(t, a, "SELECT count(*) FROM follow_whitelist WHERE mid=54", 1)
			if got := a.changeRelation(ctx, 1, 99, "block", false, true); got.Status != "rejected" || writes != 0 {
				t.Fatal(got, writes)
			}
		})
	}
}
func TestRelationsAndRace(t *testing.T) {
	ctx := context.Background()
	attr := map[string]int{"10": 0, "11": 2, "12": 6, "13": 4, "14": 0, "15": 0, "16": 0}
	calls := []string{}
	loseResponse := false
	unsafeRace := false
	a := fakeApp(t, func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/x/relation":
			mid := r.URL.Query().Get("fid")
			calls = append(calls, "get:"+mid)
			if loseResponse && mid == "14" && attr[mid] == 128 {
				payload(w, -404, nil)
				return
			}
			payload(w, 0, map[string]any{"mid": json.Number(mid), "attribute": attr[mid]})
			if mid == "15" || mid == "16" {
				if attr[mid] == 0 {
					attr[mid] = 2
				}
			}
		case "/x/relation/modify":
			if r.Method != "POST" || r.FormValue("csrf") != "mock-csrf" {
				t.Error("missing method or CSRF")
			}
			mid, act := r.FormValue("fid"), r.FormValue("act")
			calls = append(calls, act+":"+mid)
			if mid == "15" {
				payload(w, -400, nil)
				return
			}
			if mid == "16" && attr[mid] == 2 {
				unsafeRace = true
			}
			if act == "5" {
				attr[mid] = 128
			} else {
				attr[mid] = 0
			}
			if loseResponse && mid == "14" {
				http.Error(w, "network trouble", http.StatusBadGateway)
				return
			}
			payload(w, 0, nil)
		case "/x/relation/blacks":
			payload(w, 0, map[string]any{"total": 1, "list": []profile{{MID: 10, Name: "remote", Since: 42}}})
		default:
			t.Errorf("unexpected request %s", r.URL.Path)
			payload(w, -400, nil)
		}
	})
	mustExec(t, a.db, "INSERT INTO follow_sync_runs(owner,status,started,finished) VALUES(1,'ok',unixepoch(),unixepoch())")
	mustExec(t, a.db, "INSERT INTO manual_whitelist VALUES(1,9,'test',unixepoch())")
	mustExec(t, a.db, "INSERT INTO unblock_protection VALUES(1,8,'unfollow',unixepoch()+600)")
	a.autoArmed.Store(true)
	for _, mid := range []int64{1, 8, 9} {
		if got := a.changeRelation(ctx, 1, mid, "block", false, true); got.Status != "rejected" {
			t.Fatal(got)
		}
	}
	if len(calls) != 0 {
		t.Fatal(calls)
	}
	for _, mid := range []int64{11, 12, 13} {
		if got := a.changeRelation(ctx, 1, mid, "block", false, false); got.Status != "rejected" {
			t.Fatal(got)
		}
	}
	if got := a.changeRelation(ctx, 1, 10, "block", false, false); got.Status != "verified" {
		t.Fatal(got)
	}
	if want := "get:11 get:12 get:13 get:10 5:10 get:10"; strings.Join(calls, " ") != want {
		t.Fatal(calls, want)
	}
	if err := a.syncBlack(ctx); err != nil {
		t.Fatal(err)
	}
	assertCount(t, a, "SELECT count(*) FROM remote_blacklist WHERE mid=10 AND name='remote' AND since=42", 1)
	if got := a.changeRelation(ctx, 1, 10, "unblock", true, false); got.Status != "verified" {
		t.Fatal(got)
	}
	assertCount(t, a, "SELECT count(*) FROM remote_blacklist WHERE mid=10", 0)
	if got := a.changeRelation(ctx, 1, 10, "block", false, true); got.Status != "rejected" {
		t.Fatal(got)
	}
	loseResponse = true
	if got := a.changeRelation(ctx, 1, 14, "block", false, false); got.Status != "unknown" {
		t.Fatal(got)
	}
	loseResponse = false
	if got := a.changeRelation(ctx, 1, 14, "block", false, false); got.Status != "verified" {
		t.Fatal(got)
	}
	if strings.Count(strings.Join(calls, " "), "5:14") != 1 {
		t.Fatal(calls)
	}
	if got := a.changeRelation(ctx, 1, 15, "block", false, false); got.Status != "failed" || attr["15"] != 2 {
		t.Fatal(got)
	}
	// If the service overwrites a follow with a block, observing 128 cannot reveal the intervening follow.
	if got := a.changeRelation(ctx, 1, 16, "block", false, false); got.Status != "verified" || !unsafeRace {
		t.Fatal(got)
	}
	assertCount(t, a, "SELECT count(*) FROM account_actions WHERE mid=14 AND status='verified'", 1)
}

func TestQRLoginAndLocalBoundary(t *testing.T) {
	a := fakeApp(t, func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/x/passport-login/web/qrcode/generate":
			payload(w, 0, map[string]string{"qrcode_key": "fake-qr", "url": "https://account.bilibili.com/h5-app/passport/login/scan"})
		case "/x/passport-login/web/qrcode/poll":
			if r.URL.Query().Get("qrcode_key") != "fake-qr" {
				t.Error("missing challenge")
			}
			for k, v := range map[string]string{"SESSDATA": "test-encrypted-session", "bili_jct": "test-hidden-csrf", "DedeUserID": "1"} {
				http.SetCookie(w, &http.Cookie{Name: k, Value: v})
			}
			payload(w, 0, map[string]int{"code": 0})
		case "/x/web-interface/nav":
			c, err := r.Cookie("SESSDATA")
			if err != nil || c.Value != "test-encrypted-session" {
				t.Error("session was not attached on backend")
			}
			mockNav(w)
		default:
			t.Error(r.URL.Path)
		}
	})
	handler := a.handler("127.0.0.1:8765", http.NotFoundHandler())
	response := func(method, path, host, origin, header string) *httptest.ResponseRecorder {
		req := httptest.NewRequest(method, "http://"+host+path, strings.NewReader("{}"))
		req.Header.Set("Content-Type", "application/json")
		req.Header.Set("Origin", origin)
		req.Header.Set("X-BiliGuard", header)
		w := httptest.NewRecorder()
		handler.ServeHTTP(w, req)
		return w
	}
	if w := response("POST", "/api/login/qr", "evil.test", "", "1"); w.Code != 403 {
		t.Fatal(w.Code)
	}
	if w := response("POST", "/api/login/qr", "127.0.0.1:8765", "https://evil.test", "1"); w.Code != 403 {
		t.Fatal(w.Code)
	}
	if w := response("POST", "/api/login/qr", "127.0.0.1:8765", "", ""); w.Code != 403 {
		t.Fatal(w.Code)
	}
	if w := response("POST", "/api/login/qr", "127.0.0.1:8765", "", "1"); w.Code != 200 || !strings.Contains(w.Body.String(), "iVBOR") {
		t.Fatal(w.Code, w.Body.String())
	}
	if w := response("POST", "/api/login/poll", "127.0.0.1:8765", "", "1"); w.Code != 200 || w.Body.String() != "\"logged\"\n" {
		t.Fatal(w.Code, w.Body.String())
	}
	n, c, err := a.session()
	if err != nil || n.MID != 1 || c.Session != "test-encrypted-session" {
		t.Fatal(n, err)
	}
	var encrypted []byte
	if err = a.db.QueryRow("SELECT encrypted FROM account_sessions").Scan(&encrypted); err != nil || strings.Contains(string(encrypted), c.Session) || strings.Contains(string(encrypted), c.CSRF) {
		t.Fatal("unencrypted credentials", err)
	}
	if a.followStatus(1).Complete {
		t.Fatal("login should wait for fresh sync")
	}
	if w := response("POST", "/api/logout", "127.0.0.1:8765", "", "1"); w.Code != 200 {
		t.Fatal(w.Code, w.Body.String())
	}
	assertCount(t, a, "SELECT count(*) FROM account_sessions", 0)
}

func TestScannerCheckpointEvidenceAndRisk(t *testing.T) {
	var failPrimary = true
	var stopChild = true
	var firstCalls, secondCalls, childFirst, childSecond int
	makeComment := func(id, root, mid int, body string, replies int) map[string]any {
		return map[string]any{"rpid": id, "root": root, "mid": mid, "ctime": now(), "rcount": replies, "member": map[string]string{"uname": "demo", "sign": "test"}, "content": map[string]string{"message": body}}
	}
	a := fakeApp(t, func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/x/web-interface/nav":
			mockNav(w)
		case "/x/v2/reply/wbi/main":
			q := r.URL.Query()
			if q.Get("w_rid") == "" {
				t.Error("missing WBI signature")
			}
			var p map[string]string
			if json.Unmarshal([]byte(q.Get("pagination_str")), &p) != nil {
				t.Error("bad cursor")
			}
			if p["offset"] == "" {
				firstCalls++
				item := makeComment(100, 0, 10, "本鲸给主人汇报，本鲸已经看完了。", 3)
				payload(w, 0, map[string]any{"cursor": map[string]any{"is_end": false, "all_count": 5, "pagination_reply": map[string]string{"next_offset": "next"}}, "replies": []any{item}, "top_replies": []any{item}})
			} else {
				secondCalls++
				if failPrimary {
					payload(w, -404, nil)
					return
				}
				payload(w, 0, map[string]any{"cursor": map[string]any{"is_end": true, "all_count": 5}, "replies": []any{makeComment(100, 0, 10, "本鲸给主人汇报，本鲸已经看完了。", 3), makeComment(101, 0, 11, "这个 AI 话题很有趣。", 0)}})
			}
		case "/x/v2/reply/reply":
			pn := 1
			rows := []any{makeComment(102, 100, 21, "普通讨论", 0), makeComment(103, 100, 10, "再次路过", 0)}
			if r.URL.Query().Get("pn") == "2" {
				pn = 2
				childSecond++
				if stopChild {
					payload(w, -352, nil)
					return
				}
				rows = []any{makeComment(104, 100, 31, "普通讨论 2", 0)}
			} else {
				childFirst++
			}
			payload(w, 0, map[string]any{"page": map[string]int{"num": pn, "count": 4, "size": 2}, "replies": rows})
		default:
			t.Error(r.URL.Path)
		}
	})
	ctx := context.Background()
	if err := a.queue(ctx, []video{{AID: 1, BVID: "BV1xx411c7mD", Title: "Test", Expected: 5}}); err != nil {
		t.Fatal(err)
	}
	if err := a.scan(ctx, 1, 1); err == nil {
		t.Fatal("expected primary error")
	}
	assertCount(t, a, "SELECT count(*) FROM comments", 1)
	failPrimary = false
	if err := a.scan(ctx, 1, 1); !risk(err) {
		t.Fatal("expected risk stop", err)
	}
	assertCount(t, a, "SELECT count(*) FROM comments", 4)
	a.b.next = time.Time{}
	stopChild = false
	if err := a.scan(ctx, 1, 1); err != nil {
		t.Fatal(err)
	}
	assertCount(t, a, "SELECT count(*) FROM comments", 5)
	assertCount(t, a, "SELECT count(*) FROM detection_results WHERE class='AI_LIKELY'", 2)
	assertCount(t, a, "SELECT count(*) FROM detection_results WHERE class='UNCERTAIN'", 0)
	assertCount(t, a, "SELECT count(*) FROM blacklist_candidates", 1)
	assertCount(t, a, "SELECT count(*) FROM scan_threads WHERE done=1", 1)
	assertCount(t, a, "SELECT count(*) FROM scan_threads WHERE done=1 AND missing=1", 1)
	if firstCalls != 1 || secondCalls != 2 || childFirst != 1 || childSecond != 2 {
		t.Fatal(firstCalls, secondCalls, childFirst, childSecond)
	}
	if err := a.backup(); err != nil {
		t.Fatal(err)
	}
	files, err := os.ReadDir(a.dir + "/backups")
	if err != nil || len(files) != 1 {
		t.Fatal(files, err)
	}
	snapshot, err := sql.Open("sqlite", a.dir+"/backups/"+files[0].Name())
	if err != nil {
		t.Fatal(err)
	}
	defer snapshot.Close()
	var count int
	if err = snapshot.QueryRow("SELECT count(*) FROM comments").Scan(&count); err != nil || count != 5 {
		t.Fatal(count, err)
	}
}

func TestVideoKeys(t *testing.T) {
	for input, want := range map[string]url.Values{
		"https://www.bilibili.com/video/BV1xx411c7mD/?a=x": {"bvid": {"BV1xx411c7mD"}},
		"AV42": {"aid": {"42"}},
	} {
		got, ok := videoKey(input)
		if !ok || got.Encode() != want.Encode() {
			t.Fatal(input, got)
		}
	}
}

func TestStaleLiveCheckNeverWrites(t *testing.T) {
	var a *app
	a = fakeApp(t, func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/x/relation" {
			t.Errorf("unexpected write or extra check: %s", r.URL.Path)
			return
		}
		a.b.next = time.Now().Add(30 * time.Second)
		payload(w, 0, map[string]int{"mid": 2, "attribute": 0})
	})
	mustExec(t, a.db, "INSERT INTO follow_sync_runs(owner,status,started,finished) VALUES(1,'ok',unixepoch(),unixepoch())")
	if got := a.changeRelation(context.Background(), 1, 2, "block", false, false); got.Status != "failed" || got.Detail != errRelationCheckOld.Error() {
		t.Fatal(got)
	}
	assertCount(t, a, "SELECT count(*) FROM account_actions WHERE status='failed'", 1)
}

func TestWorkerPauseAndResume(t *testing.T) {
	started := make(chan struct{})
	var first = true
	a := fakeApp(t, func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/x/web-interface/nav":
			mockNav(w)
		case "/x/v2/reply/wbi/main":
			if first {
				first = false
				close(started)
				<-r.Context().Done()
				return
			}
			payload(w, 0, map[string]any{"cursor": map[string]any{"is_end": true}, "replies": nil})
		default:
			t.Error(r.URL.Path)
		}
	})
	ctx := context.Background()
	if err := a.queue(ctx, []video{{AID: 1, BVID: "BV1xx411c7mD"}}); err != nil {
		t.Fatal(err)
	}
	a.dispatch(ctx)
	select {
	case <-started:
	case <-time.After(3 * time.Second):
		t.Fatal("worker did not start")
	}
	if err := a.taskState(ctx, 1, true); err != nil {
		t.Fatal(err)
	}
	a.jobs.Wait()
	assertCount(t, a, "SELECT count(*) FROM scan_tasks WHERE status='paused'", 1)
	if err := a.taskState(ctx, 1, false); err != nil {
		t.Fatal(err)
	}
	a.dispatch(ctx)
	a.jobs.Wait()
	assertCount(t, a, "SELECT count(*) FROM scan_tasks WHERE status='done'", 1)
	assertCount(t, a, "SELECT count(*) FROM operation_logs WHERE action='更新扫描任务'", 2)
}

func TestAutomaticRequiresExplicitConsentAndFullSnapshot(t *testing.T) {
	attr := 0
	writes := 0
	a := fakeApp(t, func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/x/relation":
			if r.URL.Query().Get("fid") != "4" {
				t.Errorf("unexpected MID %s", r.URL.RawQuery)
			}
			payload(w, 0, map[string]int{"mid": 4, "attribute": attr})
		case "/x/relation/modify":
			writes++
			attr = 128
			payload(w, 0, nil)
		default:
			t.Error(r.URL.Path)
		}
	})
	for _, id := range []int64{1, 2, 3, 4} {
		mustExec(t, a.db, "INSERT INTO users VALUES(?,'test','')", id)
		mustExec(t, a.db, "INSERT INTO blacklist_candidates(mid,detected) VALUES(?,unixepoch())", id)
	}
	mustExec(t, a.db, "INSERT INTO videos VALUES(1,'BV1xx411c7mD','sample',1,0,0)")
	mustExec(t, a.db, "INSERT INTO comments VALUES(40,1,4,0,'AI declaration','AI declaration',1)")
	mustExec(t, a.db, "INSERT INTO detection_results VALUES(40,'AI_CONFIRMED','[]','[]','fixture',1)")
	mustExec(t, a.db, "INSERT INTO detection_meta(rpid,version,mode,score,filter_hit) VALUES(40,1,'cleaner',60,'')")
	mustExec(t, a.db, "INSERT INTO follow_whitelist VALUES(1,2,'test','',0,unixepoch())")
	mustExec(t, a.db, "INSERT INTO manual_whitelist VALUES(1,3,'test',unixepoch())")
	handler := a.handler("127.0.0.1:8765", http.NotFoundHandler())
	update := func(accepted bool) int {
		body := fmt.Sprintf(`{"sync_minutes":5,"interval_ms":500,"workers":2,"unfollow_hours":24,"automatic":1,"risk_accepted":%t}`, accepted)
		req := httptest.NewRequest("POST", "http://127.0.0.1:8765/api/settings", strings.NewReader(body))
		req.Header.Set("Content-Type", "application/json")
		req.Header.Set("X-BiliGuard", "1")
		w := httptest.NewRecorder()
		handler.ServeHTTP(w, req)
		return w.Code
	}
	if got := update(true); got != 400 {
		t.Fatal(got)
	}
	mustExec(t, a.db, "INSERT INTO follow_sync_runs(owner,status,expected,count,started,finished) VALUES(1,'ok',1,1,unixepoch(),unixepoch())")
	if got := update(false); got != 400 {
		t.Fatal(got)
	}
	a.autoOne(context.Background())
	if writes != 0 {
		t.Fatal(writes)
	}
	if got := update(true); got != 200 {
		t.Fatal(got)
	}
	mustExec(t, a.db, "UPDATE settings SET value='0' WHERE key='interval_ms'")
	a.autoOne(context.Background())
	a.autoOne(context.Background())
	if writes != 1 {
		t.Fatal(writes)
	}
	assertCount(t, a, "SELECT count(*) FROM account_actions WHERE mid=4 AND auto=1 AND status='verified'", 1)
}
