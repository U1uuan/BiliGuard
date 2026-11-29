package main

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

func TestRuleDebugAndAnnotationDoNotChangeProductionDetection(t *testing.T) {
	a := fakeApp(t, func(w http.ResponseWriter, r *http.Request) { t.Error("unexpected B 站 request") })
	handler := a.handler("127.0.0.1:8765", http.NotFoundHandler())
	call := func(method, path string, input any) *httptest.ResponseRecorder {
		data, _ := json.Marshal(input)
		req := httptest.NewRequest(method, "http://127.0.0.1:8765/api/"+path, strings.NewReader(string(data)))
		req.Header.Set("Content-Type", "application/json")
		req.Header.Set("X-BiliGuard", "1")
		w := httptest.NewRecorder()
		handler.ServeHTTP(w, req)
		if w.Code != 200 {
			t.Fatalf("%s %s: %d %s", method, path, w.Code, w.Body)
		}
		return w
	}
	result := []debugResult{}
	w := call("POST", "detections/debug", map[string]string{"format": "csv", "data": "text,signature\n本鲸给主人汇报，本鲸已经看完了。 ,\n这个 Token 怎么用，教程演示了用法。 ,\n"})
	if err := json.Unmarshal(w.Body.Bytes(), &result); err != nil || len(result) != 2 || result[0].Evidence.Class != likely || result[1].Evidence.Class == likely || result[0].Evidence.Offline.Score < 60 {
		t.Fatal(w.Body, err)
	}
	w = call("POST", "detections/debug", map[string]string{"format": "jsonl", "data": `{"text":"本鱼看完了，给主人汇报：这期重点是构图。"}`})
	if err := json.Unmarshal(w.Body.Bytes(), &result); err != nil || len(result) != 1 || result[0].Evidence.Class != likely {
		t.Fatal(w.Body, err)
	}
	call("POST", "detections/annotations", map[string]any{"sample": result[0].Input, "label": "human"})
	w = call("GET", "detections/annotations", nil)
	if !strings.Contains(w.Body.String(), `"label":"human"`) {
		t.Fatal(w.Body.String())
	}
	assertCount(t, a, "SELECT count(*) FROM detection_annotations", 1)
	assertCount(t, a, "SELECT count(*) FROM comments", 0)
	assertCount(t, a, "SELECT count(*) FROM blacklist_candidates", 0)
}

func TestOptionalModelIsReadOnly(t *testing.T) {
	calls := 0
	client := &http.Client{Transport: mockEndpoint(func(w http.ResponseWriter, r *http.Request) {
		calls++
		switch r.URL.Path {
		case "/api/tags":
			_ = json.NewEncoder(w).Encode(map[string]any{"models": []map[string]string{{"name": "demo:latest"}, {"name": "proxy:latest", "remote_host": "example.invalid"}}})
		case "/api/chat":
			if r.Method != "POST" {
				t.Error(r.Method)
			}
			_ = json.NewEncoder(w).Encode(map[string]any{"message": map[string]string{"content": `{"verdict":"unknown","reason":"证据不足"}`}})
		default:
			t.Error(r.URL.Path)
		}
	})}
	result, err := inspectWithOllama(context.Background(), client, ollamaLocal, "demo", "这条评论短")
	if err != nil || result.Verdict != "unknown" || calls != 2 {
		t.Fatal(result, calls, err)
	}
	if _, err = inspectWithOllama(context.Background(), client, ollamaLocal, "proxy", "不能发到远程"); err == nil || calls != 3 {
		t.Fatal(calls, err)
	}
}

func TestRemoveScanPreservesDataAndAllowsManualResume(t *testing.T) {
	a := fakeApp(t, func(w http.ResponseWriter, r *http.Request) { t.Error("unexpected B 站 request") })
	ctx := context.Background()
	v := video{AID: 1, BVID: "BV1xx411c7mD"}
	if err := a.queue(ctx, []video{v}); err != nil {
		t.Fatal(err)
	}
	mustExec(t, a.db, "UPDATE scan_tasks SET cursor='previous',primary_done=1")
	mustExec(t, a.db, "INSERT INTO users VALUES(1,'fixture','')")
	mustExec(t, a.db, "INSERT INTO comments VALUES(11,1,1,0,'example','example',1)")
	if err := a.updateScanTask(ctx, 1, "remove"); err != nil {
		t.Fatal(err)
	}
	if rows, err := a.scanRows(); err != nil || len(rows) != 0 {
		t.Fatal(rows, err)
	}
	assertCount(t, a, "SELECT count(*) FROM comments", 1)
	if err := a.queue(ctx, []video{v}); err != nil {
		t.Fatal(err)
	}
	assertCount(t, a, "SELECT count(*) FROM scan_tasks WHERE status='queued' AND cursor='previous' AND primary_done=1", 1)
}
