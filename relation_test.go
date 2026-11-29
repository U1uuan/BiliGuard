package main

import (
	"context"
	"net/http"
	"testing"
)

func TestRelationAllowsOnlyVerifiedNeutralRepresentation(t *testing.T) {
	const empty = `{"mid":0,"attribute":0,"mtime":0}`
	const blocked = `{"mid":10,"attribute":128,"mtime":40}`
	for _, tc := range []struct {
		name, action, before, after string
		wantWrite                   bool
	}{
		{"empty relation before block", "block", empty, blocked, true},
		{"empty relation after unblock", "unblock", blocked, empty, true},
		{"followed account", "block", `{"mid":10,"attribute":2}`, "", false},
		{"wrong positive ID", "block", `{"mid":11,"attribute":0,"mtime":0}`, "", false},
		{"zero ID with follow flag", "block", `{"mid":0,"attribute":2,"mtime":0}`, "", false},
		{"missing target ID", "block", `{"attribute":0,"mtime":0}`, "", false},
		{"missing timestamp with zero ID", "block", `{"mid":0,"attribute":0}`, "", false},
		{"nonzero timestamp with zero ID", "block", `{"mid":0,"attribute":0,"mtime":10}`, "", false},
		{"missing relation state", "block", `{"mid":10}`, "", false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			writes := 0
			a := fakeApp(t, func(w http.ResponseWriter, r *http.Request) {
				switch r.URL.Path {
				case "/x/relation":
					if r.URL.Query().Get("fid") != "10" {
						t.Fatal("wrong lookup target")
					}
					data := tc.before
					if writes != 0 {
						data = tc.after
					}
					_, _ = w.Write([]byte(`{"code":0,"data":` + data + `}`))
				case "/x/relation/modify":
					wantAct := "5"
					if tc.action == "unblock" {
						wantAct = "6"
					}
					if r.Method != http.MethodPost || r.FormValue("fid") != "10" || r.FormValue("act") != wantAct {
						t.Fatal("wrong modification request")
					}
					writes++
					payload(w, 0, nil)
				default:
					t.Fatal("unexpected B 站 request")
				}
			})
			mustExec(t, a.db, "INSERT INTO follow_sync_runs(owner,status,started,finished) VALUES(1,'ok',unixepoch(),unixepoch())")
			result := a.changeRelation(context.Background(), 1, 10, tc.action, false, false)
			if tc.wantWrite && (writes != 1 || result.Status != "verified") {
				t.Fatalf("writes=%d result=%+v", writes, result)
			}
			if !tc.wantWrite && (writes != 0 || result.Status != "rejected") {
				t.Fatalf("writes=%d result=%+v", writes, result)
			}
		})
	}
}
