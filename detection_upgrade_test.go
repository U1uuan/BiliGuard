package main

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

func TestCommentDecodePreservesAuthorAndLongIDs(t *testing.T) {
	var c comment
	body := `{"rpid_str":"9200000000000003","root":"9200000000000001","member":{"mid":"9100000000000001","uname":"作者"},"content":{"message":"回复 @别人：正文\n下一行"}}`
	if err := json.Unmarshal([]byte(body), &c); err != nil || c.ID != 9200000000000003 || c.Root != 9200000000000001 ||
		c.MID != 9100000000000001 || c.Member.Name != "作者" || c.Content.Message != "回复 @别人：正文\n下一行" {
		t.Fatalf("decoded %+v: %v", c, err)
	}
	if err := json.Unmarshal([]byte(`{"rpid":1,"mid":"9007199254740993","mid_str":"9007199254740994"}`), &c); err == nil {
		t.Fatal("inconsistent IDs should be rejected")
	}
}

func TestCleanerRulesAreReadOnly(t *testing.T) {
	a := fakeApp(t, func(http.ResponseWriter, *http.Request) { t.Fatal("unexpected network request") })
	h := a.handler("127.0.0.1:8765", http.NotFoundHandler())
	req := httptest.NewRequest("GET", "http://127.0.0.1:8765/api/detections/engine", nil)
	w := httptest.NewRecorder()
	h.ServeHTTP(w, req)
	if w.Code != http.StatusOK || !strings.Contains(w.Body.String(), cleanerRevision) {
		t.Fatal(w.Code, w.Body)
	}
	for _, path := range []string{"detections/engine", "rules"} {
		req = httptest.NewRequest("POST", "http://127.0.0.1:8765/api/"+path, strings.NewReader(`{"config":{"mode":"custom"}}`))
		req.Header.Set("X-BiliGuard", "1")
		w = httptest.NewRecorder()
		h.ServeHTTP(w, req)
		if w.Code < 400 {
			t.Fatal(path, w.Code, w.Body)
		}
	}
	assertCount(t, a, "SELECT count(*) FROM detection_versions", 1)
}
