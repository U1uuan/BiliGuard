package main

import (
	"database/sql"
	"encoding/csv"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/url"
	"sort"
	"strconv"
	"strings"
	"time"
	"unicode"
)

func listSearch(r *http.Request, base string, args []any, columns []string) (string, []any) {
	value := strings.TrimSpace(r.URL.Query().Get("q"))
	if value == "" || len(columns) == 0 {
		return base, args
	}
	predicates := make([]string, 0, len(columns))
	for _, column := range columns {
		predicates = append(predicates, "instr(lower(coalesce("+column+",'')),lower(?))>0")
		args = append(args, value)
	}
	return base + " WHERE (" + strings.Join(predicates, " OR ") + ")", args
}

var exportColumns = map[string][]string{
	"candidates": {"mid", "name", "score", "hits", "videos", "signature", "level", "verify", "vip", "detected", "review"},
	"black":      {"mid", "name", "since", "retained", "bvid", "rpid", "body", "reason"},
	"manual":     {"mid", "name", "note", "created"},
	"detections": {"mid", "name", "bvid", "rpid", "body", "posted", "class", "score", "rules", "keywords", "reason", "block_state", "protection", "rule_version", "detected"},
}

func (a *app) sendList(w http.ResponseWriter, r *http.Request, query, order string, args []any, offset int) error {
	view := r.PathValue("view")
	format := r.URL.Query().Get("format")
	if format == "" {
		var total int
		if err := a.reader.QueryRowContext(r.Context(), "SELECT count(*) FROM ("+query+")", args...).Scan(&total); err != nil {
			return err
		}
		rows, err := readRows(r.Context(), a.reader, query+" ORDER BY "+order+" LIMIT 50 OFFSET ?", append(args, offset)...)
		if err != nil {
			return err
		}
		w.Header().Set("X-Total-Count", strconv.Itoa(total))
		return send(w, rows)
	}
	columns := exportColumns[view]
	if len(columns) == 0 || format != "csv" && format != "json" && format != "uid" {
		return errors.New("导出格式或列表无效")
	}
	controller := http.NewResponseController(w)
	_ = controller.SetWriteDeadline(time.Now().Add(2 * time.Minute))
	defer controller.SetWriteDeadline(time.Time{})
	if format == "uid" {
		rows, err := a.reader.QueryContext(r.Context(), "SELECT DISTINCT mid FROM ("+query+") ORDER BY mid", args...)
		if err != nil {
			return err
		}
		defer rows.Close()
		w.Header().Set("Content-Type", "text/plain; charset=utf-8")
		w.Header().Set("Content-Disposition", "attachment; filename=biliguard-"+view+".txt")
		for rows.Next() {
			var mid string
			if err := rows.Scan(&mid); err != nil {
				return err
			}
			if _, err := fmt.Fprintln(w, mid); err != nil {
				return err
			}
		}
		return rows.Err()
	}
	rows, err := a.reader.QueryContext(r.Context(), "SELECT "+strings.Join(columns, ",")+" FROM ("+query+") ORDER BY "+order, args...)
	if err != nil {
		return err
	}
	defer rows.Close()
	w.Header().Set("Content-Disposition", "attachment; filename=biliguard-"+view+"."+format)
	writer := csv.NewWriter(w)
	encoder := json.NewEncoder(w)
	if format == "csv" {
		w.Header().Set("Content-Type", "text/csv; charset=utf-8")
		_, _ = w.Write([]byte("\ufeff"))
		if err = writer.Write(columns); err != nil {
			return err
		}
	} else if _, err = fmt.Fprint(w, "["); err != nil {
		return err
	}
	values := make([]string, len(columns))
	dbValues := make([]any, len(columns))
	dest := make([]any, len(columns))
	row := make(map[string]any, len(columns))
	for i := range dbValues {
		dest[i] = &dbValues[i]
	}
	first := true
	for rows.Next() {
		if err = rows.Scan(dest...); err != nil {
			return err
		}
		if format == "json" {
			if !first {
				if _, err = fmt.Fprint(w, ","); err != nil {
					return err
				}
			}
			first = false
			for i, key := range columns {
				row[key] = dbValues[i]
			}
			if err = encoder.Encode(row); err != nil {
				return err
			}
			continue
		}
		for i, cell := range dbValues {
			value := ""
			if cell != nil {
				value = fmt.Sprint(cell)
				if _, isText := cell.(string); isText {
					trimmed := strings.TrimLeftFunc(value, unicode.IsSpace)
					if strings.HasPrefix(value, "\t") || strings.HasPrefix(value, "\r") || strings.HasPrefix(value, "\n") ||
						trimmed != "" && strings.ContainsRune("=+-@", rune(trimmed[0])) {
						value = "'" + value
					}
				}
			}
			values[i] = value
		}
		if err = writer.Write(values); err != nil {
			return err
		}
	}
	if err = rows.Err(); err != nil {
		return err
	}
	if format == "json" {
		_, err = fmt.Fprintln(w, "]")
		return err
	}
	writer.Flush()
	return writer.Error()
}

func (a *app) reviewCandidate(w http.ResponseWriter, r *http.Request) error {
	var req struct {
		Owner string `json:"owner"`
		MID   string `json:"mid"`
		Kind  string `json:"kind"`
	}
	if err := decode(w, r, &req); err != nil {
		return err
	}
	mid, err := strconv.ParseInt(req.MID, 10, 64)
	if err != nil || mid <= 0 || (req.Kind != "false_positive" && req.Kind != "ignore" && req.Kind != "restore") {
		return errors.New("候选复核操作无效")
	}
	a.accounts.Lock()
	defer a.accounts.Unlock()
	n, _, err := a.session()
	if err != nil || !n.Logged || a.expired.Load() || req.Owner != num(n.MID) {
		return errors.New("请确认当前登录账号")
	}
	err = a.tx(r.Context(), func(tx *sql.Tx) error {
		if req.Kind == "restore" {
			_, err = tx.Exec("DELETE FROM candidate_reviews WHERE owner=? AND mid=?", n.MID, mid)
		} else {
			var active bool
			if err := tx.QueryRow("SELECT EXISTS(SELECT 1 FROM blacklist_candidates WHERE mid=? AND active=1)", mid).Scan(&active); err != nil {
				return err
			}
			if !active {
				return errors.New("该账号已离开候选名单")
			}
			_, err = tx.Exec("INSERT OR REPLACE INTO candidate_reviews VALUES(?,?,?,?)", n.MID, mid, req.Kind, now())
		}
		if err != nil {
			return err
		}
		return audit(tx, "复核拉黑候选", req.MID+" "+req.Kind)
	})
	if err != nil {
		return err
	}
	return send(w, true)
}

func importAccountIDs(input string) ([]int64, error) {
	input = strings.TrimSpace(strings.TrimPrefix(strings.TrimSpace(input), "\ufeff"))
	if input == "" {
		return nil, errors.New("请输入 UID 或 B 站个人主页链接")
	}
	var items []string
	if strings.HasPrefix(input, "[") {
		var records []json.RawMessage
		if err := json.Unmarshal([]byte(input), &records); err != nil {
			return nil, errors.New("导入 JSON 必须是账号数组")
		}
		for _, record := range records {
			id := record
			if len(record) > 0 && record[0] == '{' {
				var object struct {
					MID json.RawMessage `json:"mid"`
					UID json.RawMessage `json:"uid"`
				}
				if err := json.Unmarshal(record, &object); err != nil {
					return nil, errors.New("JSON 账号格式无效")
				}
				id = object.MID
				if len(id) == 0 {
					id = object.UID
				}
			}
			value, err := readBiliID(id)
			if err != nil || value <= 0 {
				return nil, errors.New("JSON 账号需要有效的 mid 或 uid")
			}
			items = append(items, num(value))
		}
	} else if head, _, _ := strings.Cut(input, "\n"); strings.Contains(head, ",") {
		reader := csv.NewReader(strings.NewReader(input))
		records, err := reader.ReadAll()
		idx := -1
		if err == nil && len(records) > 0 {
			for i, column := range records[0] {
				switch strings.ToLower(strings.TrimSpace(column)) {
				case "mid", "uid":
					idx = i
				}
			}
		}
		if idx >= 0 {
			for _, record := range records[1:] {
				items = append(items, strings.TrimSpace(record[idx]))
			}
		}
	}
	if items == nil {
		items = strings.FieldsFunc(input, func(ch rune) bool { return unicode.IsSpace(ch) || strings.ContainsRune(",，;；", ch) })
	}
	ids := make(map[int64]bool)
	for _, item := range items {
		original := item
		if strings.Contains(item, "/") {
			if strings.HasPrefix(item, "space.bilibili.com/") {
				item = "https://" + item
			}
			u, err := url.Parse(item)
			if err != nil || (u.Scheme != "https" && u.Scheme != "http") || u.Host != "space.bilibili.com" || u.User != nil {
				return nil, errors.New("个人主页链接无效")
			}
			item = strings.SplitN(strings.Trim(u.Path, "/"), "/", 2)[0]
		}
		id, err := strconv.ParseInt(item, 10, 64)
		if err != nil || id <= 0 || !strings.EqualFold(num(id), item) {
			return nil, fmt.Errorf("无法识别账号 %q", original)
		}
		ids[id] = true
		if len(ids) > 2000 {
			return nil, errors.New("每批最多导入 2000 个账号")
		}
	}
	if len(ids) == 0 {
		return nil, errors.New("导入名单为空")
	}
	result := make([]int64, 0, len(ids))
	for id := range ids {
		result = append(result, id)
	}
	sort.Slice(result, func(i, j int) bool { return result[i] < result[j] })
	return result, nil
}

func (a *app) importSelection(w http.ResponseWriter, r *http.Request) error {
	var req struct {
		Owner string `json:"owner"`
		Input string `json:"input"`
	}
	if err := decode(w, r, &req); err != nil {
		return err
	}
	ids, err := importAccountIDs(req.Input)
	if err != nil {
		return err
	}
	n, _, err := a.session()
	if err != nil || !n.Logged || a.expired.Load() || req.Owner != num(n.MID) {
		return errors.New("请确认当前登录账号")
	}
	view := r.PathValue("view")
	raw, err := json.Marshal(ids)
	if err != nil {
		return err
	}
	var query string
	var args []any
	switch view {
	case "black":
		query = "SELECT CAST(value AS TEXT) mid FROM json_each(?) WHERE value<>?"
		args = []any{string(raw), n.MID}
	case "candidates":
		query = "SELECT CAST(c.mid AS TEXT) mid FROM blacklist_candidates c WHERE " + pendingCandidateFilter + " AND c.mid IN (SELECT value FROM json_each(?))"
		args = append(candidateFilterArgs(n.MID), string(raw))
	case "detections":
		query = `SELECT DISTINCT CAST(c.mid AS TEXT) mid FROM comments c JOIN detection_meta d USING(rpid)
 WHERE d.version=(SELECT max(id) FROM detection_versions) AND c.mid IN (SELECT value FROM json_each(?))
 AND c.mid<>?
 AND NOT EXISTS(SELECT 1 FROM remote_blacklist WHERE owner=? AND mid=c.mid)
 AND NOT EXISTS(SELECT 1 FROM follow_whitelist WHERE owner=? AND mid=c.mid)
 AND NOT EXISTS(SELECT 1 FROM manual_whitelist WHERE owner=? AND mid=c.mid)
 AND NOT EXISTS(SELECT 1 FROM unblock_protection WHERE owner=? AND mid=c.mid AND until>?)`
		args = []any{string(raw), n.MID, n.MID, n.MID, n.MID, n.MID, now()}
	default:
		return errors.New("不支持导入该列表")
	}
	rows, err := a.query(query+" ORDER BY CAST(mid AS INTEGER)", args...)
	if err != nil {
		return err
	}
	out := make([]string, 0, len(rows))
	for _, row := range rows {
		out = append(out, row["mid"].(string))
	}
	return send(w, out)
}

func (a *app) importManualWhitelist(w http.ResponseWriter, r *http.Request) error {
	var req struct {
		Owner string `json:"owner"`
		Input string `json:"input"`
		Note  string `json:"note"`
	}
	if err := decode(w, r, &req); err != nil {
		return err
	}
	ids, err := importAccountIDs(req.Input)
	if err != nil {
		return err
	}
	if len(req.Note) > 1000 {
		return errors.New("备注过长")
	}
	a.accounts.Lock()
	defer a.accounts.Unlock()
	n, _, err := a.session()
	if err != nil || !n.Logged || a.expired.Load() || req.Owner != num(n.MID) {
		return errors.New("请确认当前登录账号")
	}
	var added int64
	err = a.tx(r.Context(), func(tx *sql.Tx) error {
		for _, id := range ids {
			row, err := tx.Exec("INSERT OR IGNORE INTO manual_whitelist VALUES(?,?,?,?)", n.MID, id, req.Note, now())
			if err != nil {
				return err
			}
			count, err := row.RowsAffected()
			if err != nil {
				return err
			}
			added += count
		}
		return audit(tx, "批量导入手动白名单", fmt.Sprintf("收到 %d 项，新增 %d 项", len(ids), added))
	})
	if err != nil {
		return err
	}
	return send(w, added)
}
