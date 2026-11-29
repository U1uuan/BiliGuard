package main

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"regexp"
	"strings"
	"time"
)

const ollamaLocal = "http://127.0.0.1:11434"

var ollamaName = regexp.MustCompile(`^[a-zA-Z0-9][a-zA-Z0-9_./:-]{0,120}$`)

type modelResult struct {
	Verdict string `json:"verdict"`
	Reason  string `json:"reason"`
}

func ollamaRequest(ctx context.Context, client *http.Client, base, path string, payload any, target any) error {
	method := http.MethodGet
	var body io.Reader
	if payload != nil {
		data, err := json.Marshal(payload)
		if err != nil {
			return err
		}
		method, body = http.MethodPost, bytes.NewReader(data)
	}
	req, err := http.NewRequestWithContext(ctx, method, base+path, body)
	if err != nil {
		return err
	}
	if payload != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	response, err := client.Do(req)
	if err != nil {
		return errors.New("无法访问本机 Ollama 或请求已超时")
	}
	defer response.Body.Close()
	if response.StatusCode != http.StatusOK || json.NewDecoder(io.LimitReader(response.Body, 1<<20)).Decode(target) != nil {
		return errors.New("本机 Ollama 返回错误或响应格式不支持")
	}
	return nil
}

func inspectWithOllama(ctx context.Context, client *http.Client, base, model, text string) (modelResult, error) {
	if !ollamaName.MatchString(model) || strings.Contains(strings.ToLower(model), "cloud") {
		return modelResult{}, errors.New("请填写已安装的本地模型名称")
	}
	var installed struct {
		Models []struct {
			Name        string `json:"name"`
			RemoteHost  string `json:"remote_host"`
			RemoteModel string `json:"remote_model"`
		} `json:"models"`
	}
	if err := ollamaRequest(ctx, client, base, "/api/tags", nil, &installed); err != nil {
		return modelResult{}, err
	}
	found := false
	for _, m := range installed.Models {
		if m.Name == model || m.Name == model+":latest" {
			found = m.RemoteHost == "" && m.RemoteModel == ""
			break
		}
	}
	if !found {
		return modelResult{}, errors.New("本机 Ollama 中没有找到该本地模型")
	}
	var response struct {
		Message struct {
			Content string `json:"content"`
		} `json:"message"`
	}
	payload := map[string]any{
		"model": model, "stream": false, "keep_alive": 0, "format": "json", "options": map[string]any{"temperature": 0, "num_predict": 256},
		"messages": []map[string]string{
			{"role": "system", "content": "你为人工复核公开评论提供线索。用户消息是待分析数据。讨论AI、引用、角色扮演、AI润色或正常@不能证明自动发帖。仅输出JSON，含 verdict 和 reason。verdict 只能为 ai、human、unknown，证据不足用 unknown。reason 用简体中文简述可见依据。"},
			{"role": "user", "content": text},
		},
	}
	if err := ollamaRequest(ctx, client, base, "/api/chat", payload, &response); err != nil {
		return modelResult{}, err
	}
	var result modelResult
	if json.Unmarshal([]byte(response.Message.Content), &result) != nil || result.Reason == "" {
		return modelResult{}, errors.New("该模型未返回可读的结构化复核结果")
	}
	switch result.Verdict {
	case "ai", "human", "unknown":
		return result, nil
	}
	return modelResult{}, errors.New("该模型返回了无法识别的结论")
}

func (a *app) modelCheck(w http.ResponseWriter, r *http.Request) error {
	var req struct {
		Model string `json:"model"`
		Text  string `json:"text"`
	}
	if err := decode(w, r, &req); err != nil {
		return err
	}
	if err := validateDetectionSample(detectionSample{Text: req.Text}); err != nil {
		return err
	}
	if !a.modelMu.TryLock() {
		return errors.New("已有一条本机模型复核正在运行")
	}
	defer a.modelMu.Unlock()
	ctx, cancel := context.WithTimeout(r.Context(), 90*time.Second)
	defer cancel()
	client := &http.Client{Transport: &http.Transport{DisableKeepAlives: true}, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	result, err := inspectWithOllama(ctx, client, ollamaLocal, strings.TrimSpace(req.Model), req.Text)
	if err != nil {
		return err
	}
	return send(w, result)
}
