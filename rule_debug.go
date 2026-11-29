package main

import (
	"bufio"
	"database/sql"
	"encoding/csv"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"strconv"
	"strings"
	"unicode/utf8"
)

const debugLimit = 100

type debugResult struct {
	Input      detectionSample `json:"input"`
	Evidence   evidence        `json:"evidence"`
	Protection string          `json:"protection"`
	Eligible   bool            `json:"eligible"`
}

func validateDetectionSample(sample detectionSample) error {
	if strings.TrimSpace(sample.Text) == "" || utf8.RuneCountInString(sample.Text) > 4096 {
		return errors.New("评论须有内容且不超过 4096 字符")
	}
	if len(sample.MID) > 0 {
		if mid, err := strconv.ParseInt(sample.MID, 10, 64); err != nil || mid <= 0 {
			return errors.New("账号 MID 无效")
		}
	}
	if len(sample.Video) > 120 || len(sample.Nickname) > 400 || len(sample.Signature) > 4000 || len(sample.History) > 60 {
		return errors.New("资料过长或历史超过 60 条")
	}
	if sample.AvatarBlue != nil && (*sample.AvatarBlue < 0 || *sample.AvatarBlue > 1) {
		return errors.New("头像蓝色比例须在 0 至 1 之间")
	}
	for _, h := range sample.History {
		if len(h.Video) > 120 || utf8.RuneCountInString(h.Text) > 4096 {
			return errors.New("历史评论字段过长")
		}
	}
	return nil
}

func parseDebugSamples(format, data string) ([]detectionSample, error) {
	output := make([]detectionSample, 0)
	switch format {
	case "jsonl":
		scanner := bufio.NewScanner(strings.NewReader(strings.TrimPrefix(data, "\ufeff")))
		scanner.Buffer(make([]byte, 4096), 128<<10)
		for line := 1; scanner.Scan(); line++ {
			raw := strings.TrimSpace(scanner.Text())
			if raw == "" {
				continue
			}
			var sample detectionSample
			if err := json.Unmarshal([]byte(raw), &sample); err != nil {
				return nil, fmt.Errorf("第 %d 行 JSONL 无效", line)
			}
			output = append(output, sample)
			if len(output) > debugLimit {
				break
			}
		}
		if err := scanner.Err(); err != nil {
			return nil, err
		}
	case "csv":
		reader := csv.NewReader(strings.NewReader(strings.TrimPrefix(data, "\ufeff")))
		headers, err := reader.Read()
		if err != nil {
			return nil, errors.New("CSV 缺少表头")
		}
		columns := map[string]int{}
		for i, header := range headers {
			columns[strings.ToLower(strings.TrimSpace(header))] = i
		}
		if _, ok := columns["text"]; !ok {
			return nil, errors.New("CSV 必须包含 text 列")
		}
		for row := 2; row <= debugLimit+2; row++ {
			record, err := reader.Read()
			if errors.Is(err, io.EOF) {
				break
			}
			if err != nil {
				return nil, fmt.Errorf("第 %d 条 CSV 记录格式错误", row)
			}
			get := func(k string) string {
				if i, ok := columns[k]; ok {
					return record[i]
				}
				return ""
			}
			sample := detectionSample{Text: get("text"), Nickname: get("nickname"), Signature: get("signature"), MID: get("mid"), Video: get("video")}
			if v := get("posted"); v != "" {
				sample.Posted, err = strconv.ParseInt(v, 10, 64)
				if err != nil {
					return nil, fmt.Errorf("第 %d 条 CSV 的 posted 无效", row)
				}
			}
			if v := get("history"); v != "" && json.Unmarshal([]byte(v), &sample.History) != nil {
				return nil, fmt.Errorf("第 %d 条 CSV 的 history 无效", row)
			}
			output = append(output, sample)
		}
	default:
		return nil, errors.New("只支持 JSONL 和 CSV")
	}
	if len(output) == 0 || len(output) > debugLimit {
		return nil, errors.New("每批须包含 1 至 100 条评论")
	}
	return output, nil
}

func (a *app) debugRules(w http.ResponseWriter, r *http.Request) error {
	var req struct {
		Sample detectionSample `json:"sample"`
		Format string          `json:"format"`
		Data   string          `json:"data"`
	}
	if err := decode(w, r, &req); err != nil {
		return err
	}
	samples := []detectionSample{req.Sample}
	if req.Format != "" {
		var err error
		samples, err = parseDebugSamples(req.Format, req.Data)
		if err != nil {
			return err
		}
	}
	for i, s := range samples {
		if err := validateDetectionSample(s); err != nil {
			return fmt.Errorf("第 %d 条：%w", i+1, err)
		}
	}
	results := make([]debugResult, 0, len(samples))
	account, _, err := a.session()
	if err != nil {
		return err
	}
	err = a.tx(r.Context(), func(tx *sql.Tx) error {
		detector, err := newCleanerEvaluation(tx)
		if err != nil {
			return err
		}
		for _, sample := range samples {
			e, err := detector.debugSample(sample)
			if err != nil {
				return err
			}
			mid, _ := strconv.ParseInt(sample.MID, 10, 64)
			protection := ""
			if account.MID > 0 && mid > 0 {
				err = tx.QueryRow(`SELECT CASE WHEN ?=? THEN '自己的账号'
				WHEN EXISTS(SELECT 1 FROM follow_whitelist WHERE owner=? AND mid=?) THEN '已关注'
				WHEN EXISTS(SELECT 1 FROM manual_whitelist WHERE owner=? AND mid=?) THEN '手动白名单'
				WHEN EXISTS(SELECT 1 FROM unblock_protection WHERE owner=? AND mid=? AND until>?) THEN '保护期'
				ELSE '' END`, account.MID, mid, account.MID, mid, account.MID, mid, account.MID, mid, now()).Scan(&protection)
				if err != nil {
					return err
				}
			}
			results = append(results, debugResult{Input: sample, Evidence: e, Protection: protection, Eligible: protection == "" && (e.Class == likely || e.Class == confirmed)})
		}
		return nil
	})
	if err != nil {
		return err
	}
	return send(w, results)
}
func (a *app) annotateDetection(w http.ResponseWriter, r *http.Request) error {
	var req struct {
		Sample detectionSample `json:"sample"`
		Label  string          `json:"label"`
	}
	if err := decode(w, r, &req); err != nil {
		return err
	}
	if err := validateDetectionSample(req.Sample); err != nil {
		return err
	}
	switch req.Label {
	case "ai", "human", "unknown":
	default:
		return errors.New("人工标注无效")
	}
	data, err := json.Marshal(req.Sample)
	if err != nil {
		return err
	}
	err = a.tx(r.Context(), func(tx *sql.Tx) error {
		if _, err := tx.Exec("INSERT INTO detection_annotations(sample,label,annotated) VALUES(?,?,?)", string(data), req.Label, now()); err != nil {
			return err
		}
		return audit(tx, "新增检测测试样本", req.Label)
	})
	if err != nil {
		return err
	}
	return send(w, true)
}
func (a *app) exportAnnotations(w http.ResponseWriter, r *http.Request) error {
	rows, err := a.db.QueryContext(r.Context(), "SELECT sample,label,annotated FROM detection_annotations ORDER BY id")
	if err != nil {
		return err
	}
	defer rows.Close()
	w.Header().Set("Content-Type", "application/x-ndjson; charset=utf-8")
	w.Header().Set("Content-Disposition", "attachment; filename=biliguard-ai-annotations.jsonl")
	for rows.Next() {
		var data, label string
		var timestamp int64
		if err = rows.Scan(&data, &label, &timestamp); err != nil {
			return err
		}
		var fields map[string]any
		if err = json.Unmarshal([]byte(data), &fields); err != nil {
			return err
		}
		fields["label"], fields["source"], fields["annotated"] = label, "local-review", timestamp
		if err = send(w, fields); err != nil {
			return err
		}
	}
	return rows.Err()
}
