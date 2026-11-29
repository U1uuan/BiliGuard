package main

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"
)

func readWorklist(t *testing.T, a *app, path string, output any) {
	t.Helper()
	router := a.handler("127.0.0.1:8765", http.NotFoundHandler())
	req := httptest.NewRequest(http.MethodGet, "http://127.0.0.1:8765/api/"+path, nil)
	w := httptest.NewRecorder()
	router.ServeHTTP(w, req)
	if w.Code != http.StatusOK {
		t.Fatalf("%s: %d %s", path, w.Code, w.Body)
	}
	if err := json.Unmarshal(w.Body.Bytes(), output); err != nil {
		t.Fatal(err)
	}
}

func TestConfirmedBlocksLeaveCurrentOwnerCandidateList(t *testing.T) {
	blocked := false
	a := fakeApp(t, func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/x/relation":
			attr := 0
			if blocked {
				attr = 128
			}
			payload(w, 0, map[string]int{"mid": 10, "attribute": attr})
		case "/x/relation/modify":
			if r.FormValue("fid") != "10" || r.FormValue("act") != "5" {
				t.Fatal("unexpected relationship update")
			}
			blocked = true
			payload(w, 0, nil)
		default:
			t.Fatalf("unexpected route %s", r.URL.Path)
		}
	})
	mustExec(t, a.db, "INSERT INTO users VALUES(10,'new candidate',''),(11,'previously handled',''),(12,'other account blocked','')")
	mustExec(t, a.db, "INSERT INTO blacklist_candidates(mid,detected) VALUES(10,1),(11,1),(12,1)")
	mustExec(t, a.db, "INSERT INTO remote_blacklist VALUES(1,11,'existing','',1),(2,12,'other owner','',1)")
	mustExec(t, a.db, "INSERT INTO follow_sync_runs(owner,status,started,finished) VALUES(1,'ok',unixepoch(),unixepoch())")
	var candidates []struct {
		MID string `json:"mid"`
	}
	readWorklist(t, a, "list/candidates", &candidates)
	if len(candidates) != 2 || candidates[0].MID != "10" || candidates[1].MID != "12" {
		t.Fatal(candidates)
	}
	if got := a.changeRelation(context.Background(), 1, 10, "block", false, false); got.Status != "verified" {
		t.Fatal(got)
	}
	readWorklist(t, a, "list/candidates", &candidates)
	if len(candidates) != 1 || candidates[0].MID != "12" {
		t.Fatal(candidates)
	}
	var ids []string
	readWorklist(t, a, "selection/candidates", &ids)
	if len(ids) != 1 || ids[0] != "12" {
		t.Fatal(ids)
	}
	var dash struct {
		Candidates int `json:"candidates"`
	}
	readWorklist(t, a, "dashboard", &dash)
	if dash.Candidates != 1 {
		t.Fatal(dash)
	}
	assertCount(t, a, "SELECT count(*) FROM blacklist_candidates", 3)
	assertCount(t, a, "SELECT count(*) FROM remote_blacklist WHERE owner=1", 2)
}

func TestCompletedScansStayInHistoryOnly(t *testing.T) {
	a := fakeApp(t, func(http.ResponseWriter, *http.Request) { t.Fatal("unexpected B 站 request") })
	mustExec(t, a.db, `INSERT INTO videos VALUES
 (1,'BV1xx411c7mD','Done',1,0,7),(2,'BV1xx411c7mE','Working',1,0,7),
 (3,'BV1xx411c7mF','Failed',1,0,7),(4,'BV1xx411c7mG','Removed',1,0,7)`)
	mustExec(t, a.db, "INSERT INTO scan_tasks(aid,status,updated) VALUES(1,'done',1),(2,'running',2),(3,'failed',3),(4,'removed',4)")
	mustExec(t, a.db, "INSERT INTO users VALUES(10,'sample','')")
	mustExec(t, a.db, "INSERT INTO comments VALUES(100,1,10,0,'sample','',1)")
	active, err := a.scanRows()
	if err != nil || len(active) != 2 || active[0]["status"] != "failed" || active[1]["status"] != "running" {
		t.Fatal(active, err)
	}
	var history []struct {
		AID      string `json:"aid"`
		Status   string `json:"status"`
		Comments int    `json:"primary_count"`
	}
	readWorklist(t, a, "scans/completed", &history)
	if len(history) != 1 || history[0].AID != "1" || history[0].Status != "done" || history[0].Comments != 1 {
		t.Fatal(history)
	}
	readWorklist(t, a, "scans/completed?page=1", &history)
	if len(history) != 0 {
		t.Fatal(history)
	}
	assertCount(t, a, "SELECT count(*) FROM scan_tasks", 4)
	assertCount(t, a, "SELECT count(*) FROM comments", 1)
}
