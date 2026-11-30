package main

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"slices"
	"strings"
	"testing"
)

func TestBlacklistRotationOnExplicitCapacityError(t *testing.T) {
	for _, tc := range []struct {
		name                                                                        string
		enable, pinnedAll, brokenSnapshot, targetChanged, unknownRelease, fullAgain bool
		wantRelease, wantRetry                                                      bool
	}{
		{name: "off by default"},
		{name: "oldest unpinned", enable: true, wantRelease: true, wantRetry: true},
		{name: "all retained", enable: true, pinnedAll: true},
		{name: "snapshot incomplete", enable: true, brokenSnapshot: true},
		{name: "target now followed", enable: true, targetChanged: true},
		{name: "release unverified", enable: true, unknownRelease: true, wantRelease: true},
		{name: "still full after one release", enable: true, fullAgain: true, wantRelease: true, wantRetry: true},
	} {
		t.Run(tc.name, func(t *testing.T) {
			attributes := map[string]int{"10": 0, "20": 128, "21": 128, "22": 128, "23": 128}
			var writes []string
			readsOfTarget := 0
			blockAttempts := 0
			syncs := 0
			a := fakeApp(t, func(w http.ResponseWriter, r *http.Request) {
				switch r.URL.Path {
				case "/x/relation":
					mid := r.URL.Query().Get("fid")
					if mid == "10" {
						readsOfTarget++
						if tc.targetChanged && readsOfTarget == 3 {
							attributes[mid] = 2
						}
					}
					if tc.unknownRelease && mid == "21" && attributes[mid] == 0 {
						payload(w, -404, nil)
						return
					}
					payload(w, 0, map[string]any{"mid": json.Number(mid), "attribute": attributes[mid]})
				case "/x/relation/modify":
					mid, act := r.FormValue("fid"), r.FormValue("act")
					writes = append(writes, act+":"+mid)
					switch act {
					case "5":
						blockAttempts++
						if blockAttempts == 1 || tc.fullAgain {
							payload(w, 22008, nil)
							return
						}
						attributes[mid] = 128
					case "6":
						attributes[mid] = 0
					default:
						t.Fatalf("unexpected action: %s", act)
					}
					payload(w, 0, nil)
				case "/x/relation/blacks":
					syncs++
					total := 4
					if tc.brokenSnapshot {
						total++
					}
					payload(w, 0, map[string]any{"total": total, "list": []profile{{MID: 22, Since: 400}, {MID: 23, Since: 0}, {MID: 20, Since: 100}, {MID: 21, Since: 200}}})
				default:
					t.Fatalf("unexpected route: %s", r.URL.Path)
				}
			})
			mustExec(t, a.db, "INSERT INTO follow_sync_runs(owner,status,started,finished) VALUES(1,'ok',unixepoch(),unixepoch())")
			mustExec(t, a.db, "INSERT INTO blacklist_retention VALUES(1,20),(2,21)")
			if tc.pinnedAll {
				mustExec(t, a.db, "INSERT INTO blacklist_retention VALUES(1,21),(1,22)")
			}
			if tc.enable {
				mustExec(t, a.db, "INSERT INTO settings VALUES(?,1)", blackRotationKey(1))
			}
			result := a.changeRelation(context.Background(), 1, 10, "block", false, false)
			want := []string{"5:10"}
			if tc.wantRelease {
				want = append(want, "6:21")
			}
			if tc.wantRetry {
				want = append(want, "5:10")
			}
			if !slices.Equal(writes, want) || (syncs > 0) != tc.enable {
				t.Fatalf("writes %v, syncs %d, result %+v", writes, syncs, result)
			}
			success := tc.wantRetry && !tc.fullAgain
			if (result.Status == "verified") != success || result.stopBatch == success {
				t.Fatalf("unexpected result: %+v", result)
			}
			if attributes["20"] != 128 || attributes["22"] != 128 || attributes["23"] != 128 {
				t.Fatal(attributes)
			}
			if success {
				assertCount(t, a, "SELECT count(*) FROM account_actions WHERE owner=1 AND mid=21 AND action='unblock' AND auto=1 AND status='verified'", 1)
				assertCount(t, a, "SELECT count(*) FROM remote_blacklist WHERE owner=1 AND mid=21", 0)
				assertCount(t, a, "SELECT count(*) FROM remote_blacklist WHERE owner=1 AND mid=10", 1)
				if !strings.Contains(result.Detail, "21") || readsOfTarget != 5 {
					t.Fatal(result, readsOfTarget)
				}
			}
		})
	}
}

func TestBlacklistRetentionAndRotationSettings(t *testing.T) {
	a := fakeApp(t, func(http.ResponseWriter, *http.Request) { t.Fatal("unexpected B 站 request") })
	mustExec(t, a.db, "INSERT INTO remote_blacklist VALUES(1,11,'older','',5),(1,12,'newer','',6),(2,11,'another owner','',3)")
	h := a.handler("127.0.0.1:8765", http.NotFoundHandler())
	call := func(method, path, body string, code int) string {
		t.Helper()
		r := httptest.NewRequest(method, "http://127.0.0.1:8765/api/"+path, strings.NewReader(body))
		r.Header.Set("Content-Type", "application/json")
		r.Header.Set("X-BiliGuard", "1")
		w := httptest.NewRecorder()
		h.ServeHTTP(w, r)
		if w.Code != code {
			t.Fatal(path, w.Code, w.Body)
		}
		return strings.TrimSpace(w.Body.String())
	}
	call("POST", "blacklist/retention", `{"owner":"1","mid":"11","retain":true}`, 200)
	call("POST", "blacklist/retention", `{"owner":"1","mid":"20","retain":true}`, 400)
	if got := call("GET", "selection/black?retained=1", "", 200); got != `["11"]` {
		t.Fatal(got)
	}
	if got := call("GET", "list/black?retained=1", "", 200); strings.Contains(got, `"mid":"12"`) || !strings.Contains(got, `"mid":"11"`) {
		t.Fatal(got)
	}
	call("POST", "settings", `{"owner":"1","sync_minutes":5,"interval_ms":800,"workers":2,"unfollow_hours":24,"automatic":0,"rotate_blacklist":1}`, 200)
	if a.integer(blackRotationKey(1), 0) != 1 || a.integer(blackRotationKey(2), 0) != 0 {
		t.Fatal("rotation setting is not owner scoped")
	}
	call("POST", "blacklist/retention", `{"owner":"1","mid":"11","retain":false}`, 200)
	if got := call("GET", "selection/black?retained=1", "", 200); got != `[]` {
		t.Fatal(got)
	}
}

func TestBlacklistMigrationPreservesRemoteList(t *testing.T) {
	dir := t.TempDir()
	old, err := openStore(dir)
	if err != nil {
		t.Fatal(err)
	}
	mustExec(t, old.db, "DROP TABLE blacklist_retention; PRAGMA user_version=5")
	mustExec(t, old.db, "INSERT INTO remote_blacklist VALUES(1,11,'test','',5)")
	if err = old.db.Close(); err != nil {
		t.Fatal(err)
	}
	upgraded, err := openStore(dir)
	if err != nil {
		t.Fatal(err)
	}
	defer upgraded.db.Close()
	a := newApp(upgraded, newBili())
	assertCount(t, a, "PRAGMA user_version", 7)
	assertCount(t, a, "SELECT count(*) FROM remote_blacklist", 1)
	assertCount(t, a, "SELECT count(*) FROM blacklist_retention", 0)
	backups, err := filepath.Glob(filepath.Join(dir, "backups", "before-blacklist-v6-*.db"))
	if err != nil || len(backups) != 1 {
		t.Fatal(backups, err)
	}
}
