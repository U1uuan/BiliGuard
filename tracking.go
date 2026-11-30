package main

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"unicode/utf8"
)

type trackingState struct {
	Uploader string `json:"uploader"`
	Mode     string `json:"mode"`
	Next     int64  `json:"next"`
	Message  string `json:"message"`
}

func (a *app) searchDynamics(ctx context.Context, uploader int64, cursor string) ([]video, string, error) {
	if uploader <= 0 || len(cursor) > 150 {
		return nil, "", errors.New("动态查询参数无效")
	}
	_, c, err := a.session()
	if err != nil {
		return nil, "", err
	}
	var response struct {
		HasMore bool   `json:"has_more"`
		Offset  string `json:"offset"`
		Items   []struct {
			ID    string `json:"id_str"`
			Basic struct {
				OID         string `json:"rid_str"`
				CommentID   string `json:"comment_id_str"`
				CommentType int    `json:"comment_type"`
			} `json:"basic"`
			Modules struct {
				Author struct {
					MID       json.RawMessage `json:"mid"`
					Name      string          `json:"name"`
					Published int64           `json:"pub_ts"`
				} `json:"module_author"`
				Dynamic struct {
					Description struct {
						Text string `json:"text"`
					} `json:"desc"`
				} `json:"module_dynamic"`
				Stat struct {
					Comment struct {
						Count int `json:"count"`
					} `json:"comment"`
				} `json:"module_stat"`
			} `json:"modules"`
		} `json:"items"`
	}
	q := url.Values{"host_mid": {num(uploader)}, "offset": {cursor}, "platform": {"web"}}
	if err = a.b.read(ctx, c, a.interval(800), "/x/polymer/web-dynamic/v1/feed/space", q, &response); err != nil {
		return nil, "", err
	}
	items := []video{}
	for _, post := range response.Items {
		author := post.Modules.Author
		owner, err := readBiliID(author.MID)
		if err != nil || owner != uploader {
			continue
		}
		id, err := strconv.ParseInt(post.ID, 10, 64)
		if err != nil || id <= 0 {
			continue
		}
		oid, err := strconv.ParseInt(post.Basic.OID, 10, 64)
		if err != nil || oid <= 0 {
			oid, err = strconv.ParseInt(post.Basic.CommentID, 10, 64)
		}
		if err != nil || oid <= 0 || post.Basic.CommentType != 11 && post.Basic.CommentType != 17 {
			continue
		}
		label := "动态 " + num(id)
		title := strings.Join(strings.Fields(post.Modules.Dynamic.Description.Text), " ")
		runes := []rune(title)
		if len(runes) > 160 {
			title = string(runes[:160]) + "…"
		}
		if !utf8.ValidString(title) || title == "" {
			title = label
		}
		items = append(items, video{AID: -id, BVID: label, Title: title, MID: owner, Published: author.Published, Expected: max(0, post.Modules.Stat.Comment.Count), Uploader: author.Name, CommentOID: oid, CommentType: post.Basic.CommentType})
	}
	next := ""
	if response.HasMore && len(response.Offset) <= 150 && response.Offset != cursor {
		next = response.Offset
	}
	return items, next, a.markScanned(ctx, items)
}

func (a *app) tracking(w http.ResponseWriter, r *http.Request) error {
	if r.Method == http.MethodPost {
		var req trackingState
		if err := decode(w, r, &req); err != nil {
			return err
		}
		if req.Mode != "" && req.Mode != "videos" && req.Mode != "dynamic" && req.Mode != "both" {
			return errors.New("追扫范围无效")
		}
		if req.Mode == "" {
			req.Uploader = ""
		} else {
			ids, err := importAccountIDs(req.Uploader)
			if err != nil || len(ids) != 1 {
				return errors.New("请输入一个 UP 主 UID 或主页地址")
			}
			req.Uploader = num(ids[0])
		}
		a.tasks.Lock()
		err := a.tx(r.Context(), func(tx *sql.Tx) error {
			if _, err := tx.Exec("UPDATE scan_tasks SET status='paused',updated=?,error='' WHERE status='queued' AND origin='tracking'", now()); err != nil {
				return err
			}
			if _, err := tx.Exec("INSERT OR REPLACE INTO settings VALUES('track_uid',?),('track_mode',?),('track_next','0'),('track_message',''),('track_cache','')", req.Uploader, req.Mode); err != nil {
				return err
			}
			return audit(tx, "设置 UP 主追扫", req.Uploader+" "+req.Mode)
		})
		a.tasks.Unlock()
		if err != nil {
			return err
		}
	}
	state, _, err := a.trackStatus()
	if err != nil {
		return err
	}
	return send(w, state)
}

func (a *app) trackStatus() (trackingState, string, error) {
	var s trackingState
	var cache string
	err := a.db.QueryRow(`SELECT
 coalesce((SELECT value FROM settings WHERE key='track_uid'),''),
 coalesce((SELECT value FROM settings WHERE key='track_mode'),''),
 CAST(coalesce((SELECT value FROM settings WHERE key='track_next'),'0') AS INTEGER),
 coalesce((SELECT value FROM settings WHERE key='track_message'),''),
 coalesce((SELECT value FROM settings WHERE key='track_cache'),'')`).Scan(&s.Uploader, &s.Mode, &s.Next, &s.Message, &cache)
	return s, cache, err
}

func (a *app) pollTracking(ctx context.Context) error {
	if paused, err := a.automaticScansPaused(ctx); err != nil || paused {
		return err
	}
	s, raw, err := a.trackStatus()
	if err != nil || s.Mode == "" {
		return err
	}
	slots, err := rankingSlots(a.db)
	if err != nil || slots == 0 {
		return err
	}
	var items []video
	next := s.Next
	var fetchErr error
	if s.Next <= now() {
		next = now() + rankingInterval
		uploader, err := strconv.ParseInt(s.Uploader, 10, 64)
		if err != nil || uploader <= 0 {
			return errors.New("已保存的追扫账号无效")
		}
		if s.Mode == "videos" || s.Mode == "both" {
			items, _, fetchErr = a.searchPage(ctx, "", 1, uploader)
		}
		if fetchErr == nil && (s.Mode == "dynamic" || s.Mode == "both") {
			var dynamic []video
			dynamic, _, fetchErr = a.searchDynamics(ctx, uploader, "")
			items = append(items, dynamic...)
		}
	} else if raw != "" {
		if err = json.Unmarshal([]byte(raw), &items); err != nil {
			return err
		}
	} else {
		return nil
	}
	a.tasks.Lock()
	defer a.tasks.Unlock()
	return a.tx(ctx, func(tx *sql.Tx) error {
		var active bool
		err := tx.QueryRow(`SELECT coalesce((SELECT value FROM settings WHERE key='track_uid'),'')=?
 AND coalesce((SELECT value FROM settings WHERE key='track_mode'),'')=?
 AND coalesce((SELECT value FROM settings WHERE key='scan_hold'),'0')='0'
 AND coalesce((SELECT value FROM settings WHERE key='scan_alert'),'')=''`, s.Uploader, s.Mode).Scan(&active)
		if err != nil || !active {
			return err
		}
		message := "已检查最新投稿或动态"
		if fetchErr != nil {
			message = "追扫读取失败：" + fetchErr.Error()
			items = nil
			if risk(fetchErr) {
				if err := stopRanking(tx, message); err != nil {
					return err
				}
				if _, err := tx.Exec("INSERT OR REPLACE INTO settings VALUES('scan_alert',?)", message); err != nil {
					return err
				}
				if _, err := tx.Exec("UPDATE scan_tasks SET status='paused',error=?,updated=? WHERE status IN ('queued','running')", message, now()); err != nil {
					return err
				}
				for _, cancel := range a.active {
					cancel()
				}
				if err := audit(tx, "平台限制请求，暂停追扫", message); err != nil {
					return err
				}
			}
		}
		slots, err := rankingSlots(tx)
		if err != nil {
			return err
		}
		var queue, remaining []video
		for _, item := range items {
			var present bool
			if err := tx.QueryRow("SELECT EXISTS(SELECT 1 FROM scan_tasks WHERE aid=?)", item.AID).Scan(&present); err != nil {
				return err
			}
			if present {
				continue
			}
			if len(queue) < slots {
				queue = append(queue, item)
			} else {
				remaining = append(remaining, item)
			}
		}
		if _, err = queueVideos(tx, queue, "tracking"); err != nil {
			return err
		}
		if len(queue) > 0 {
			message = "已加入 " + strconv.Itoa(len(queue)) + " 个追扫任务"
		}
		data := ""
		if len(remaining) > 0 {
			raw, _ := json.Marshal(remaining)
			data = string(raw)
		}
		_, err = tx.Exec("INSERT OR REPLACE INTO settings VALUES('track_next',?),('track_cache',?),('track_message',?)", next, data, message)
		return err
	})
}
