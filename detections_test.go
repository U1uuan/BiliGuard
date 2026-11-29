package main

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"testing"
)

func TestDetectionFiltersAndDirectBlock(t *testing.T) {
	attr := 0
	writes := 0
	a := fakeApp(t, func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/x/relation/blacks":
			payload(w, 0, map[string]any{"total": 1, "list": []profile{{MID: 10, Name: "blocked"}}})
		case "/x/relation":
			if r.URL.Query().Get("fid") != "11" {
				t.Error(r.URL.RawQuery)
			}
			payload(w, 0, map[string]int{"mid": 11, "attribute": attr})
		case "/x/relation/modify":
			writes++
			attr = 128
			payload(w, 0, nil)
		default:
			t.Error(r.URL.Path)
		}
	})
	mustExec(t, a.db, "INSERT INTO videos VALUES(1,'BV1xx411c7mD','test',1,0,0)")
	mustExec(t, a.db, "INSERT INTO follow_sync_runs(owner,status,started,finished) VALUES(1,'ok',unixepoch(),unixepoch())")
	mustExec(t, a.db, "INSERT INTO follow_whitelist VALUES(1,12,'followed','',0,unixepoch())")
	mustExec(t, a.db, "UPDATE follow_sync_runs SET expected=1,count=1")
	for _, entry := range []struct {
		mid          int
		class, rules string
	}{
		{10, confirmed, `["声明"]`}, {11, likely, `["重复","模板"]`}, {12, human, `[]`}, {13, uncertain, `[]`},
	} {
		mustExec(t, a.db, "INSERT INTO users VALUES(?,'test','')", entry.mid)
		mustExec(t, a.db, "INSERT INTO comments VALUES(?,1,?,0,'评论','评论',1)", entry.mid, entry.mid)
		mustExec(t, a.db, "INSERT INTO detection_results VALUES(?,?,?,'[]','理由',1)", entry.mid, entry.class, entry.rules)
		mustExec(t, a.db, "INSERT INTO detection_meta VALUES(?,1,'cleaner',60,'')", entry.mid)
	}
	mustExec(t, a.db, "INSERT INTO remote_blacklist VALUES(2,11,'other owner','',1)")
	h := a.handler("127.0.0.1:8765", http.NotFoundHandler())
	call := func(method, path, body string) *httptest.ResponseRecorder {
		req := httptest.NewRequest(method, "http://127.0.0.1:8765/api/"+path, strings.NewReader(body))
		req.Header.Set("Content-Type", "application/json")
		req.Header.Set("X-BiliGuard", "1")
		w := httptest.NewRecorder()
		h.ServeHTTP(w, req)
		if w.Code != http.StatusOK {
			t.Fatalf("%s %s: %d %s", method, path, w.Code, w.Body)
		}
		return w
	}
	list := func(params url.Values) []map[string]any {
		var rows []map[string]any
		w := call("GET", "list/detections?"+params.Encode(), "")
		if err := json.Unmarshal(w.Body.Bytes(), &rows); err != nil {
			t.Fatal(err)
		}
		return rows
	}
	if got := list(url.Values{"block": {"unknown"}}); len(got) != 4 {
		t.Fatal(got)
	}
	call("POST", "sync/black", "{}")
	if got := list(url.Values{"block": {"blocked"}}); len(got) != 1 || got[0]["mid"] != "10" {
		t.Fatal(got)
	}
	if got := list(url.Values{"block": {"unblocked"}, "reason": {"rule:重复", "rule:声明"}, "verdict": {likely}}); len(got) != 1 || got[0]["mid"] != "11" {
		t.Fatal(got)
	}
	if got := list(url.Values{"reason": {"rule:重复", "rule:声明"}}); len(got) != 2 {
		t.Fatal(got)
	}
	if got := list(url.Values{"reason": {"none:HUMAN_ORIGINAL"}}); len(got) != 1 || got[0]["protection"] != "follow" {
		t.Fatal(got)
	}
	var reasons []struct {
		Key   string
		Count int
	}
	if err := json.Unmarshal(call("GET", "detections/reasons?mid=11", "").Body.Bytes(), &reasons); err != nil || len(reasons) != 2 || reasons[0].Count != 1 || reasons[1].Count != 1 {
		t.Fatal(reasons, err)
	}
	call("POST", "relationships", `{"action":"block","mids":["11"],"confirm":true,"protect":true}`)
	if got := list(url.Values{"block": {"blocked"}, "reason": {"rule:模板"}}); len(got) != 1 || got[0]["mid"] != "11" || writes != 1 {
		t.Fatal(got, writes)
	}
	mustExec(t, a.db, "INSERT INTO account_actions(owner,mid,action,status,detail,time) VALUES(1,11,'unblock','unknown','',unixepoch())")
	if got := list(url.Values{"block": {"unknown"}}); len(got) != 1 || got[0]["mid"] != "11" {
		t.Fatal(got)
	}
}

func TestScanSpeedPresetsLeaveReviewModeIndependent(t *testing.T) {
	a := fakeApp(t, func(w http.ResponseWriter, r *http.Request) { t.Error("unexpected B 站 request") })
	a.autoArmed.Store(true)
	mustExec(t, a.db, "UPDATE settings SET value='1' WHERE key='automatic'")
	h := a.handler("127.0.0.1:8765", http.NotFoundHandler())
	for _, preset := range scanSpeeds {
		req := httptest.NewRequest("POST", "http://127.0.0.1:8765/api/scans/speed", strings.NewReader(`{"key":"`+preset.Key+`"}`))
		req.Header.Set("Content-Type", "application/json")
		req.Header.Set("X-BiliGuard", "1")
		w := httptest.NewRecorder()
		h.ServeHTTP(w, req)
		if w.Code != 200 || currentSpeed(a.integer("workers", 0), a.integer("interval_ms", 0)).Key != preset.Key {
			t.Fatal(w.Code, w.Body)
		}
	}
	if !a.autoArmed.Load() || a.integer("automatic", 0) != 1 {
		t.Fatal("review mode changed")
	}
}
