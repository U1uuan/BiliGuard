package main

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strconv"
	"strings"
	"testing"
)

func TestAccountSelectionIncludesAllPagesAndSkipsProtected(t *testing.T) {
	a := fakeApp(t, func(http.ResponseWriter, *http.Request) { t.Fatal("selection called B 站") })
	mustExec(t, a.db, `WITH RECURSIVE ids(mid) AS (SELECT 1 UNION ALL SELECT mid+1 FROM ids WHERE mid<61)
 INSERT INTO users SELECT mid,'test','' FROM ids`)
	mustExec(t, a.db, "INSERT INTO blacklist_candidates(mid,detected,active) SELECT mid,1,mid<>6 FROM users")
	mustExec(t, a.db, "INSERT INTO follow_whitelist VALUES(1,2,'follow','',0,0)")
	mustExec(t, a.db, "INSERT INTO manual_whitelist VALUES(1,3,'',0)")
	mustExec(t, a.db, "INSERT INTO unblock_protection VALUES(1,4,'unblock',unixepoch()+3600)")
	mustExec(t, a.db, "INSERT INTO remote_blacklist VALUES(1,5,'blocked','',1),(2,7,'other owner','',1)")
	mustExec(t, a.db, "INSERT INTO unblock_protection VALUES(1,7,'unfollow',unixepoch()-1)")
	h := a.handler("127.0.0.1:8765", http.NotFoundHandler())
	get := func(path string, code int) []string {
		t.Helper()
		w := httptest.NewRecorder()
		h.ServeHTTP(w, httptest.NewRequest(http.MethodGet, "http://127.0.0.1:8765/api/selection/"+path, nil))
		if w.Code != code {
			t.Fatalf("%s: %d %s", path, w.Code, w.Body)
		}
		var ids []string
		if code == http.StatusOK {
			if err := json.Unmarshal(w.Body.Bytes(), &ids); err != nil {
				t.Fatal(err)
			}
		}
		return ids
	}
	if ids := get("candidates?owner=1", 200); len(ids) != 55 || ids[0] != "7" || ids[len(ids)-1] != "61" {
		t.Fatal(ids)
	}
	if ids := get("black", 200); len(ids) != 1 || ids[0] != "5" {
		t.Fatal(ids)
	}
	get("candidates?owner=2", 400)
}

func TestRelationBatchSignalsStopOnLastResult(t *testing.T) {
	requests := 0
	a := fakeApp(t, func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/x/relation" {
			t.Fatalf("unexpected request: %s", r.URL.Path)
		}
		requests++
		if requests == 50 {
			payload(w, -352, nil)
			return
		}
		fid, _ := strconv.Atoi(r.URL.Query().Get("fid"))
		payload(w, 0, map[string]int{"mid": fid, "attribute": 0})
	})
	ids := []string{}
	for mid := 2; mid <= 51; mid++ {
		ids = append(ids, strconv.Itoa(mid))
	}
	h := a.handler("127.0.0.1:8765", http.NotFoundHandler())
	call := func(owner string) *httptest.ResponseRecorder {
		body, _ := json.Marshal(map[string]any{"mids": ids, "owner": owner, "action": "unblock", "confirm": true})
		r := httptest.NewRequest(http.MethodPost, "http://127.0.0.1:8765/api/relationships", strings.NewReader(string(body)))
		r.Header.Set("Content-Type", "application/json")
		r.Header.Set("X-BiliGuard", "1")
		w := httptest.NewRecorder()
		h.ServeHTTP(w, r)
		return w
	}
	if w := call("2"); w.Code != 400 || requests != 0 {
		t.Fatal(w.Code, requests, w.Body)
	}
	w := call("1")
	var results []actionResult
	if err := json.Unmarshal(w.Body.Bytes(), &results); err != nil || w.Code != 200 || len(results) != 50 || w.Header().Get("X-BiliGuard-Batch-Stopped") != "1" || requests != 50 {
		t.Fatal(w.Code, len(results), requests, w.Header(), err)
	}
}
