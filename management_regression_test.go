package main

import (
	"context"
	"database/sql"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

func localCall(a *app, method, path, body string) *httptest.ResponseRecorder {
	r := httptest.NewRequest(method, "http://127.0.0.1:8765"+path, strings.NewReader(body))
	if method == http.MethodPost {
		r.Header.Set("Content-Type", "application/json")
		r.Header.Set("X-BiliGuard", "1")
	}
	w := httptest.NewRecorder()
	a.handler("127.0.0.1:8765", http.NotFoundHandler()).ServeHTTP(w, r)
	return w
}

func TestCandidateReviewSearchAndExport(t *testing.T) {
	a := fakeApp(t, func(http.ResponseWriter, *http.Request) { t.Error("unexpected upstream call") })
	mustExec(t, a.db, "INSERT INTO users VALUES(1,'self',''),(2,'Aki',''),(3,'White',''),(4,'Follow',''),(5,'Protected','')")
	mustExec(t, a.db, "INSERT INTO blacklist_candidates(mid,detected,active) SELECT mid,1,1 FROM users")
	mustExec(t, a.db, "INSERT INTO user_profiles VALUES(2,'=note',1)")
	mustExec(t, a.db, "INSERT INTO detection_profiles VALUES(2,4,0,1)")
	mustExec(t, a.db, "INSERT INTO follow_whitelist VALUES(1,4,'Follow','',0,0)")
	mustExec(t, a.db, "INSERT INTO unblock_protection VALUES(1,5,'unfollow',unixepoch()+3600)")
	w := localCall(a, "POST", "/api/protection/import", `{"owner":"1","input":"uid,name\n3,White","note":"test"}`)
	if w.Code != 200 || strings.TrimSpace(w.Body.String()) != "1" {
		t.Fatal(w.Code, w.Body)
	}
	w = localCall(a, "GET", "/api/list/candidates?q=aki", "")
	if w.Code != 200 || w.Header().Get("X-Total-Count") != "1" || !strings.Contains(w.Body.String(), `"level":4`) {
		t.Fatal(w.Code, w.Body)
	}
	w = localCall(a, "GET", "/api/list/candidates?format=csv", "")
	if w.Code != 200 || !strings.Contains(w.Body.String(), "'=note") {
		t.Fatal(w.Code, w.Body)
	}
	w = localCall(a, "POST", "/api/candidates/review", `{"owner":"1","mid":"2","kind":"false_positive"}`)
	if w.Code != 200 {
		t.Fatal(w.Code, w.Body)
	}
	w = localCall(a, "GET", "/api/list/candidates", "")
	if w.Code != 200 || w.Header().Get("X-Total-Count") != "0" {
		t.Fatal(w.Code, w.Body)
	}
	w = localCall(a, "GET", "/api/list/candidates?reviewed=1", "")
	if w.Code != 200 || w.Header().Get("X-Total-Count") != "1" {
		t.Fatal(w.Code, w.Body)
	}
	w = localCall(a, "GET", "/api/dashboard", "")
	if w.Code != 200 || !strings.Contains(w.Body.String(), `"candidates":0`) {
		t.Fatal(w.Code, w.Body)
	}
}

func TestCompletedScanResetsCheckpointsAndKeepsEvidence(t *testing.T) {
	a := fakeApp(t, func(http.ResponseWriter, *http.Request) { t.Error("unexpected network") })
	ctx := context.Background()
	v := video{AID: 1, BVID: "BV1xx411c7mD", Title: "fixture"}
	if err := a.queue(ctx, []video{v}); err != nil {
		t.Fatal(err)
	}
	mustExec(t, a.db, "INSERT INTO users VALUES(2,'Aki','')")
	mustExec(t, a.db, "INSERT INTO comments VALUES(90,1,2,0,'first','first',1)")
	for _, removed := range []bool{false, true} {
		mustExec(t, a.db, "UPDATE scan_tasks SET status='done',cursor='previous',primary_done=1 WHERE id=1")
		mustExec(t, a.db, "INSERT INTO scan_cursors VALUES(1,'previous')")
		mustExec(t, a.db, "INSERT INTO scan_threads(task,root,done) VALUES(1,90,1)")
		if removed {
			if err := a.updateScanTask(ctx, 1, "remove"); err != nil {
				t.Fatal(err)
			}
		}
		if err := a.queue(ctx, []video{v}); err != nil {
			t.Fatal(err)
		}
		assertCount(t, a, "SELECT count(*) FROM scan_tasks WHERE status='queued' AND cursor='' AND primary_done=0", 1)
		assertCount(t, a, "SELECT count(*) FROM scan_threads", 0)
		assertCount(t, a, "SELECT count(*) FROM scan_cursors", 0)
		assertCount(t, a, "SELECT count(*) FROM comments", 1)
	}
	w := localCall(a, "POST", "/api/scan/bulk/pause", "{}")
	if w.Code != 200 {
		t.Fatal(w.Code, w.Body)
	}
	assertCount(t, a, "SELECT count(*) FROM scan_tasks WHERE status='paused'", 1)
	w = localCall(a, "POST", "/api/scan/bulk/resume", "{}")
	if w.Code != 200 {
		t.Fatal(w.Code, w.Body)
	}
	assertCount(t, a, "SELECT count(*) FROM scan_tasks WHERE status='queued'", 1)
}

func TestShareLinkAndDynamicScanUseCorrectIdentifiers(t *testing.T) {
	a := fakeApp(t, func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/short":
			if r.URL.Host != "b23.tv" || r.Header.Get("Cookie") != "" || r.URL.RawQuery != "" {
				t.Error("unsafe short-link request")
			}
			w.Header().Set("Location", "https://www.bilibili.com/video/BV1xx411c7mD?from=share")
			w.WriteHeader(http.StatusFound)
		case "/x/web-interface/view":
			if r.URL.Query().Get("bvid") != "BV1xx411c7mD" {
				t.Error(r.URL)
			}
			payload(w, 0, map[string]any{"aid": 1, "bvid": "BV1xx411c7mD", "title": "test", "owner": map[string]any{"mid": 2, "name": "Uploader"}})
		case "/x/polymer/web-dynamic/v1/feed/space":
			if r.URL.Query().Get("host_mid") != "2" {
				t.Error(r.URL)
			}
			payload(w, 0, json.RawMessage(`{"items":[{"id_str":"1063487284684259332","basic":{"rid_str":"349795473","comment_type":11},"modules":{"module_author":{"mid":"2","name":"Uploader"}}}]}`))
		case "/x/web-interface/nav":
			mockNav(w)
		case "/x/v2/reply/wbi/main":
			if r.URL.Query().Get("oid") != "349795473" || r.URL.Query().Get("type") != "11" {
				t.Error(r.URL)
			}
			payload(w, 0, json.RawMessage(`{"cursor":{"is_end":true,"all_count":1},"replies":[{"rpid":99,"mid":3,"root":0,"rcount":0,"content":{"message":"test"}}]}`))
		default:
			t.Errorf("unexpected path: %s", r.URL.Path)
		}
	})
	ctx := context.Background()
	v, _, err := a.searchPage(ctx, "【分享标题】 https://b23.tv/short?token=fixture", 1, 0)
	if err != nil || len(v) != 1 || v[0].Uploader != "Uploader" {
		t.Fatal(v, err)
	}
	v, _, err = a.searchDynamics(ctx, 2, "")
	if err != nil || len(v) != 1 || v[0].AID >= 0 {
		t.Fatal(v, err)
	}
	if err = a.queue(ctx, v); err != nil {
		t.Fatal(err)
	}
	if err = a.scan(ctx, 1, v[0].AID); err != nil {
		t.Fatal(err)
	}
	assertCount(t, a, "SELECT count(*) FROM comments WHERE rpid=99 AND aid<0", 1)
}

func TestStoredRulesAndFingerprints(t *testing.T) {
	a := fakeApp(t, func(http.ResponseWriter, *http.Request) { t.Error("unexpected upstream call") })
	w := localCall(a, "POST", "/api/detections/engine", `{"threshold":35,"disabled":["level-low"],"custom":[{"name":"test regex","kind":"regex","pattern":"作者已确认","weight":20}],"fingerprints":true}`)
	if w.Code != 200 {
		t.Fatal(w.Code, w.Body)
	}
	ctx := context.Background()
	if err := a.tx(ctx, func(tx *sql.Tx) error {
		d, err := newCleanerEvaluation(tx)
		if err != nil {
			return err
		}
		e, err := d.debugSample(detectionSample{Text: "作者已确认，这只是规则测试样本。"})
		if err != nil {
			return err
		}
		if e.Offline.Score != 20 || e.Version != 2 {
			return fmt.Errorf("unexpected configured score/version: %d/%d", e.Offline.Score, e.Version)
		}
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	first := makeFingerprint("我重新检查了整个视频，从开头到结尾记录了主人要求的操作过程和明确的测试结果")
	second := makeFingerprint("我重新检查了整个视频，从开头到结尾记录了主人要求的操作过程和明确的测试结果。")
	first.aid, second.aid = 1, 2
	if first.exact == second.exact || first.normalized != second.normalized || !repeatedFingerprints([]commentFingerprint{first, second})[2] {
		t.Fatal(first, second)
	}
}

func TestCookieRenewalConfirmsAfterStoringEncryptedSession(t *testing.T) {
	var appUnderTest *app
	calls := 0
	a := fakeApp(t, func(w http.ResponseWriter, r *http.Request) {
		calls++
		switch r.URL.Path {
		case "/x/passport-login/web/cookie/info":
			payload(w, 0, map[string]any{"refresh": true, "timestamp": 1780000000123})
		case "/x/passport-login/web/cookie/refresh":
			_ = r.ParseForm()
			if r.Form.Get("refresh_token") != "old-key" || r.Form.Get("refresh_csrf") != "aabbccddeeff001122" || r.Form.Get("source") != "main_web" {
				t.Error("unexpected renewal request")
			}
			http.SetCookie(w, &http.Cookie{Name: "SESSDATA", Value: "replacement"})
			http.SetCookie(w, &http.Cookie{Name: "bili_jct", Value: "replacement-csrf"})
			http.SetCookie(w, &http.Cookie{Name: "DedeUserID", Value: "1"})
			payload(w, 0, map[string]any{"status": 0, "refresh_token": "new-key"})
		case "/x/web-interface/nav":
			if c, _ := r.Cookie("SESSDATA"); c == nil || c.Value != "replacement" {
				t.Error("identity must use updated credential")
			}
			mockNav(w)
		case "/x/passport-login/web/confirm/refresh":
			_ = r.ParseForm()
			_, saved, err := appUnderTest.session()
			if err != nil || saved.RefreshToken != "new-key" || saved.PendingConfirm != "old-key" || r.Form.Get("csrf") != "replacement-csrf" {
				t.Error("confirmation sent before saving")
			}
			payload(w, 0, nil)
		default:
			if !strings.HasPrefix(r.URL.Path, "/correspond/1/") {
				t.Errorf("unexpected endpoint %s", r.URL.Path)
				return
			}
			_, _ = w.Write([]byte(`<div id="1-name">aabbccddeeff001122</div>`))
		}
	})
	appUnderTest = a
	ctx := context.Background()
	n, c, err := a.session()
	if err != nil {
		t.Fatal(err)
	}
	c.RefreshToken = "old-key"
	if err = a.saveSession(ctx, n, c); err != nil {
		t.Fatal(err)
	}
	if err = a.refreshSession(ctx); err != nil {
		t.Fatal(err)
	}
	_, saved, err := a.session()
	if err != nil || calls != 5 || saved.PendingConfirm != "" || saved.RefreshToken != "new-key" {
		t.Fatal("incorrect persisted refresh status", calls, err)
	}
	assertCount(t, a, "SELECT count(*) FROM operation_logs WHERE detail LIKE '%replacement%' OR detail LIKE '%old-key%' OR detail LIKE '%new-key%'", 0)
}

func TestOpenAICompatibleModelUsesLocalEndpoints(t *testing.T) {
	client := &http.Client{Transport: mockEndpoint(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Host != "127.0.0.1:54321" {
			t.Errorf("unexpected model host %s", r.URL.Host)
		}
		switch r.URL.Path {
		case "/v1/models":
			_, _ = w.Write([]byte(`{"data":[{"id":"fixture-model"}]}`))
		case "/v1/chat/completions":
			_, _ = w.Write([]byte(`{"choices":[{"message":{"content":"{\"verdict\":\"unknown\",\"reason\":\"测试模型\"}"}}]}`))
		default:
			t.Errorf("unexpected path %s", r.URL.Path)
		}
	})}
	endpoint := modelEndpoint{Provider: "openai", Address: "http://127.0.0.1:54321/v1"}
	result, err := inspectWithModel(context.Background(), client, endpoint, "fixture-model", "待复核原文")
	if err != nil || result.Verdict != "unknown" {
		t.Fatal(result, err)
	}
	endpoint.Address = "https://example.com"
	if err = endpoint.validate(); err == nil {
		t.Fatal("nonlocal endpoint accepted")
	}
}
