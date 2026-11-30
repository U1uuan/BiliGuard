package main

import (
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/url"
	"strconv"
	"strings"
)

func protectionIDs(mids []string) (string, error) {
	if len(mids) == 0 {
		return "", errors.New("尚未选择账号")
	}
	ids := make([]int64, 0, len(mids))
	for _, value := range mids {
		mid, err := strconv.ParseInt(value, 10, 64)
		if err != nil || mid <= 0 {
			return "", errors.New("UID 无效")
		}
		ids = append(ids, mid)
	}
	raw, err := json.Marshal(ids)
	return string(raw), err
}

func (a *app) removeUnblockProtections(w http.ResponseWriter, r *http.Request) error {
	var req struct {
		Owner   string   `json:"owner"`
		MIDs    []string `json:"mids"`
		Confirm bool     `json:"confirm"`
	}
	if err := decode(w, r, &req); err != nil {
		return err
	}
	if !req.Confirm {
		return errors.New("请确认批量解除保护")
	}
	ids, err := protectionIDs(req.MIDs)
	if err != nil {
		return err
	}
	a.accounts.Lock()
	defer a.accounts.Unlock()
	n, _, err := a.session()
	if err != nil {
		return err
	}
	if !n.Logged || req.Owner != num(n.MID) {
		return errors.New("请确认当前登录账号后重新选择名单")
	}
	var removed int64
	err = a.tx(r.Context(), func(tx *sql.Tx) error {
		result, e := tx.Exec(`DELETE FROM unblock_protection WHERE owner=? AND kind='unblock' AND until>?
 AND mid IN (SELECT value FROM json_each(?))`, n.MID, now(), ids)
		if e != nil {
			return e
		}
		removed, e = result.RowsAffected()
		if e != nil || removed == 0 {
			return e
		}
		return audit(tx, "批量解除取消拉黑保护", fmt.Sprintf("账号 %d，移除 %d 项", n.MID, removed))
	})
	if err != nil {
		return err
	}
	return send(w, map[string]int64{"removed": removed})
}

func (a *app) protectionNames(w http.ResponseWriter, r *http.Request) error {
	var req struct {
		Owner string   `json:"owner"`
		MIDs  []string `json:"mids"`
		Scope string   `json:"scope"`
	}
	if err := decode(w, r, &req); err != nil {
		return err
	}
	if len(req.MIDs) > 50 {
		return errors.New("每页最多查询 50 个用户名")
	}
	ids, err := protectionIDs(req.MIDs)
	if err != nil {
		return err
	}
	n, c, err := a.session()
	if err != nil {
		return err
	}
	if !n.Logged || a.expired.Load() || req.Owner != num(n.MID) {
		return errors.New("请确认当前登录账号")
	}
	query := `SELECT DISTINCT CAST(p.mid AS TEXT) mid, coalesce(u.name,'') name
 FROM unblock_protection p LEFT JOIN users u USING(mid) WHERE p.owner=? AND p.until>?
 AND p.mid IN (SELECT value FROM json_each(?))`
	args := []any{n.MID, now(), ids}
	if req.Scope == "manual" {
		query = `SELECT CAST(p.mid AS TEXT) mid,coalesce(u.name,'') name
 FROM manual_whitelist p LEFT JOIN users u USING(mid) WHERE p.owner=? AND p.mid IN (SELECT value FROM json_each(?))`
		args = []any{n.MID, ids}
	} else if req.Scope != "" && req.Scope != "protection" {
		return errors.New("查询名单无效")
	}
	rows, err := a.query(query, args...)
	if err != nil {
		return err
	}
	names := make(map[string]string, len(rows))
	var missing []string
	for _, row := range rows {
		mid, name := row["mid"].(string), row["name"].(string)
		if strings.TrimSpace(name) != "" {
			names[mid] = name
		} else {
			missing = append(missing, mid)
		}
	}
	if len(missing) == 0 {
		return send(w, names)
	}
	var cards map[string]struct {
		MID  json.RawMessage `json:"mid"`
		Name string          `json:"name"`
	}
	err = a.b.read(r.Context(), c, a.interval(800), "/x/polymer/pc-electron/v1/user/cards",
		url.Values{"uids": {strings.Join(missing, ",")}}, &cards)
	if err != nil {
		return err
	}
	err = a.tx(r.Context(), func(tx *sql.Tx) error {
		for _, mid := range missing {
			card, ok := cards[mid]
			if !ok || strings.TrimSpace(card.Name) == "" {
				continue
			}
			id, err := readBiliID(card.MID)
			if err != nil || num(id) != mid {
				continue
			}
			if _, err = tx.Exec(`INSERT INTO users(mid,name,face) VALUES(?,?,'')
 ON CONFLICT(mid) DO UPDATE SET name=excluded.name WHERE trim(users.name)=''`, id, card.Name); err != nil {
				return err
			}
			names[mid] = card.Name
		}
		return nil
	})
	if err != nil {
		return err
	}
	return send(w, names)
}
