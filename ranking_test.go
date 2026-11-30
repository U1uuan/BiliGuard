package main

import (
	"context"
	"database/sql"
	"net/http"
	"net/http/httptest"
	"reflect"
	"strings"
	"testing"
)

func TestRankingUsesFreeSlotsAndWaitsForBatch(t *testing.T) {
	ctx := context.Background()
	var scanned []string
	rankingCalls := 0
	a := fakeApp(t, func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/x/web-interface/ranking/v2":
			rankingCalls++
			if r.URL.Query().Get("rid") != "0" || r.URL.Query().Get("type") != "all" {
				t.Error(r.URL.RawQuery)
			}
			list := []remoteVideo{
				{AID: 3, BVID: "BV1xx411c7mD", Title: "first"},
				{AID: 7, BVID: "BV1xx411c7mE", Title: "existing"},
				{AID: 5, BVID: "BV1xx411c7mF", Title: "second"},
				{AID: 3, BVID: "BV1xx411c7mD", Title: "duplicate"},
				{AID: 9, BVID: "BV1xx411c7mG", Title: "third"},
			}
			payload(w, 0, map[string]any{"list": list})
		case "/x/web-interface/nav":
			mockNav(w)
		case "/x/v2/reply/wbi/main":
			scanned = append(scanned, r.URL.Query().Get("oid"))
			payload(w, 0, map[string]any{"cursor": map[string]any{"is_end": true}, "replies": nil})
		default:
			t.Error(r.URL.Path)
		}
	})
	if err := a.queue(ctx, []video{{AID: 7, BVID: "BV1xx411c7mE"}}); err != nil {
		t.Fatal(err)
	}
	mustExec(t, a.db, "UPDATE scan_tasks SET status='done' WHERE aid=7")
	if err := a.pollRanking(ctx); err != nil || rankingCalls != 0 {
		t.Fatal(rankingCalls, err)
	}
	if err := a.setRanking(ctx, true); err != nil {
		t.Fatal(err)
	}
	if err := a.pollRanking(ctx); err != nil {
		t.Fatal(err)
	}
	if err := a.pollRanking(ctx); err != nil || rankingCalls != 1 {
		t.Fatal(rankingCalls, err)
	}
	assertCount(t, a, "SELECT count(*) FROM scan_tasks WHERE origin='ranking'", 2)
	mustExec(t, a.db, "UPDATE scan_tasks SET status='running' WHERE aid=3")
	mustExec(t, a.db, "UPDATE scan_tasks SET status='done' WHERE aid=5")
	if err := a.pollRanking(ctx); err != nil {
		t.Fatal(err)
	}
	assertCount(t, a, "SELECT count(*) FROM scan_tasks WHERE origin='ranking'", 2)
	assertCount(t, a, "SELECT count(*) FROM scan_tasks a JOIN scan_tasks b ON a.id<b.id WHERE a.aid=3 AND b.aid=5", 1)
	mustExec(t, a.db, "UPDATE scan_tasks SET status='done' WHERE aid=3")
	if err := a.pollRanking(ctx); err != nil || rankingCalls != 1 {
		t.Fatal(rankingCalls, err)
	}
	assertCount(t, a, "SELECT count(*) FROM scan_tasks WHERE aid=9 AND status='queued'", 1)
	if err := a.setRanking(ctx, false); err != nil {
		t.Fatal(err)
	}
	a.dispatch(ctx)
	a.jobs.Wait()
	if len(scanned) != 0 {
		t.Fatal(scanned)
	}
	if err := a.setRanking(ctx, true); err != nil {
		t.Fatal(err)
	}
	a.dispatch(ctx)
	a.jobs.Wait()
	if !reflect.DeepEqual(scanned, []string{"9"}) {
		t.Fatal(scanned)
	}
}

func TestRankingStopsOnPlatformRestriction(t *testing.T) {
	ctx := context.Background()
	a := fakeApp(t, func(w http.ResponseWriter, r *http.Request) { payload(w, -352, nil) })
	if err := a.setRanking(ctx, true); err != nil {
		t.Fatal(err)
	}
	if err := a.pollRanking(ctx); err != nil {
		t.Fatal(err)
	}
	state, err := a.rankingStatus()
	if err != nil || state.Enabled || state.Message == "" {
		t.Fatal(state, err)
	}
	assertCount(t, a, "SELECT count(*) FROM scan_tasks", 0)
}

func TestCleanerRecheckUsesCalloutsAndRawPageHistory(t *testing.T) {
	ctx := context.Background()
	a := fakeApp(t, func(http.ResponseWriter, *http.Request) { t.Error("unexpected network request") })
	for i := 1; i <= 3; i++ {
		mustExec(t, a.db, "INSERT INTO videos VALUES(?,'BV1xx411c7mD','test',99,0,0)", i)
	}
	mustExec(t, a.db, "INSERT INTO users VALUES(10,'水面',''),(11,'评论者',''),(12,'普通用户','')")
	mustExec(t, a.db, "INSERT INTO detection_profiles(mid,level) VALUES(10,4),(11,4),(12,4)")
	mustExec(t, a.db, `INSERT INTO comments VALUES
	   (100,1,10,0,'本鲸想了很久。','',1),
	   (102,2,10,0,'本鲸想了很久。','',1),(103,3,10,0,'本鲸想了很久。','',1),
	   (104,3,12,0,'本账号由程序托管。','',1)`)
	var reply comment
	reply.ID, reply.MID, reply.Root, reply.Posted = 101, 11, 100, 1
	reply.Content.Message = "回复 @水面：你是AI吧"
	if err := a.tx(ctx, func(tx *sql.Tx) error { _, err := recordComment(tx, 1, 100, reply); return err }); err != nil {
		t.Fatal(err)
	}
	mustExec(t, a.db, "INSERT INTO detection_results SELECT rpid,'AI_CONFIRMED','[]','[]','旧分类',1 FROM comments")
	req := httptest.NewRequest("POST", "/api/detections/recheck", strings.NewReader(`{}`))
	req.Header.Set("Content-Type", "application/json")
	a.autoArmed.Store(true)
	if err := a.beginRecheck(httptest.NewRecorder(), req); err != nil {
		t.Fatal(err)
	}
	for range 2 {
		if err := a.previewBatch(ctx, 1); err != nil {
			t.Fatal(err)
		}
	}
	assertCount(t, a, "SELECT count(*) FROM detection_results WHERE class='AI_CONFIRMED'", 5)
	assertCount(t, a, "SELECT count(*) FROM detection_preview WHERE rpid=100 AND score=62 AND class='AI_LIKELY'", 1)
	assertCount(t, a, "SELECT count(*) FROM detection_preview WHERE rpid IN (102,103) AND score=60 AND class='AI_LIKELY'", 2)
	assertCount(t, a, "SELECT count(*) FROM detection_preview WHERE rpid=104 AND class='NO_EVIDENCE'", 1)
	req.SetPathValue("id", "1")
	if err := a.applyRecheck(httptest.NewRecorder(), req); err != nil {
		t.Fatal(err)
	}
	assertCount(t, a, "SELECT count(*) FROM detection_results WHERE class='AI_LIKELY'", 3)
	assertCount(t, a, "SELECT count(*) FROM blacklist_candidates WHERE active=1 AND mid=10", 1)
	if a.autoArmed.Load() {
		t.Fatal("recheck left automatic block enabled")
	}
}

func TestLegacyCountMismatchTasksAreRequeuedWithCheckpoint(t *testing.T) {
	dir := t.TempDir()
	raw, err := sql.Open("sqlite", dir+"/biliguard.db")
	if err != nil {
		t.Fatal(err)
	}
	mustExec(t, raw, schema)
	mustExec(t, raw, "PRAGMA user_version=1")
	mustExec(t, raw, "INSERT INTO videos VALUES(1,'BV1xx411c7mD','a',1,1,100),(2,'BV1xx411c7mE','b',1,1,100)")
	mustExec(t, raw, `INSERT INTO scan_tasks(aid,status,cursor,primary_done,error,updated) VALUES
  (1,'failed','saved',1,'二级评论已到末页，但唯一评论数 13 少于接口报告的 15',1),
  (2,'failed','saved',1,'B 站接口返回代码 -404',1)`)
	mustExec(t, raw, "INSERT INTO scan_threads VALUES(1,10,3,55,0)")
	if err = raw.Close(); err != nil {
		t.Fatal(err)
	}
	s, err := openStore(dir)
	if err != nil {
		t.Fatal(err)
	}
	defer s.db.Close()
	a := newApp(s, newBili())
	assertCount(t, a, "SELECT count(*) FROM scan_tasks WHERE aid=1 AND status='queued' AND primary_done=1 AND cursor='saved'", 1)
	assertCount(t, a, "SELECT count(*) FROM scan_tasks WHERE aid=2 AND status='failed'", 1)
	assertCount(t, a, "SELECT count(*) FROM scan_threads WHERE task=1 AND next_page=3 AND missing=0", 1)
}
