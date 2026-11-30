package main

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

func TestSelectAndRemoveAllUnblockProtections(t *testing.T) {
	a := fakeApp(t, func(http.ResponseWriter, *http.Request) { t.Fatal("批量解除本地保护不应发起远程操作") })
	mustExec(t, a.db, `WITH RECURSIVE ids(mid) AS (SELECT 10 UNION ALL SELECT mid+1 FROM ids WHERE mid<64)
 INSERT INTO unblock_protection SELECT 1,mid,'unblock',unixepoch()+60 FROM ids`)
	mustExec(t, a.db, "INSERT INTO unblock_protection VALUES(1,9100000000000011,'unblock',unixepoch()+60),(1,10,'unfollow',unixepoch()+60),(2,10,'unblock',unixepoch()+60),(1,80,'unblock',1)")
	var ids []string
	readWorklist(t, a, "selection/protection?owner=1", &ids)
	if len(ids) != 56 || ids[0] != "10" || ids[55] != "9100000000000011" {
		t.Fatal(ids)
	}
	mustExec(t, a.db, "INSERT INTO unblock_protection VALUES(1,99,'unblock',unixepoch()+60)")
	post := func(owner string, confirm bool) *httptest.ResponseRecorder {
		body, _ := json.Marshal(map[string]any{"owner": owner, "mids": ids, "confirm": confirm})
		return postProtectionFixture(a, "batch", string(body))
	}
	if r := post("1", false); r.Code != 400 {
		t.Fatal(r.Code, r.Body)
	}
	if r := post("2", true); r.Code != 400 {
		t.Fatal(r.Code, r.Body)
	}
	w := post("1", true)
	if w.Code != 200 || !strings.Contains(w.Body.String(), `"removed":56`) {
		t.Fatal(w.Code, w.Body)
	}
	assertCount(t, a, "SELECT count(*) FROM unblock_protection WHERE owner=1 AND kind='unfollow'", 1)
	assertCount(t, a, "SELECT count(*) FROM unblock_protection WHERE owner=2", 1)
	assertCount(t, a, "SELECT count(*) FROM unblock_protection WHERE owner=1 AND mid IN (80,99)", 2)
}

func TestProtectionNamesUseLocalAndRemoteProfiles(t *testing.T) {
	calls := 0
	a := fakeApp(t, func(w http.ResponseWriter, r *http.Request) {
		calls++
		if r.URL.Path != "/x/polymer/pc-electron/v1/user/cards" || r.URL.Query().Get("uids") != "11" {
			t.Fatal(r.URL)
		}
		payload(w, 0, map[string]any{
			"11": map[string]any{"mid": "11", "name": "查询到的昵称"},
			"12": map[string]any{"mid": 12, "name": "不属于本次请求"},
		})
	})
	mustExec(t, a.db, "INSERT INTO unblock_protection VALUES(1,11,'unblock',unixepoch()+60),(1,10,'unblock',unixepoch()+60),(2,12,'unblock',unixepoch()+60)")
	mustExec(t, a.db, "INSERT INTO remote_blacklist VALUES(1,10,'历史昵称','',1)")
	var rows []struct{ MID, Name string }
	readWorklist(t, a, "list/protection", &rows)
	if len(rows) != 2 || rows[0].Name != "历史昵称" || rows[1].Name != "" {
		t.Fatal(rows)
	}
	w := postProtectionFixture(a, "names", `{"owner":"1","mids":["11","12"]}`)
	if w.Code != 200 || !strings.Contains(w.Body.String(), "查询到的昵称") || calls != 1 {
		t.Fatal(w.Code, w.Body, calls)
	}
	if w = postProtectionFixture(a, "names", `{"owner":"1","mids":["11"]}`); w.Code != 200 || calls != 1 {
		t.Fatal(w.Code, w.Body, calls)
	}
	if err := a.finishAction(0, 1, 10, 0, "verified", "已核验"); err != nil {
		t.Fatal(err)
	}
	readWorklist(t, a, "list/protection", &rows)
	if len(rows) != 2 || rows[0].Name != "历史昵称" || rows[1].Name != "查询到的昵称" {
		t.Fatal(rows)
	}
	assertCount(t, a, "SELECT count(*) FROM users WHERE mid=12", 0)
}

func postProtectionFixture(a *app, path, body string) *httptest.ResponseRecorder {
	w := httptest.NewRecorder()
	r := httptest.NewRequest(http.MethodPost, "http://127.0.0.1:8765/api/protection/"+path, strings.NewReader(body))
	r.Header.Set("Content-Type", "application/json")
	r.Header.Set("X-BiliGuard", "1")
	a.handler("127.0.0.1:8765", http.NotFoundHandler()).ServeHTTP(w, r)
	return w
}
