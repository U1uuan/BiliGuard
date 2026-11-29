package main

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"net/url"
)

const rankingInterval = 15 * 60

type rankingState struct {
	Enabled bool   `json:"enabled"`
	Next    int64  `json:"next"`
	Message string `json:"message"`
}

func (a *app) rankingStatus() (rankingState, error) {
	var state rankingState
	err := a.db.QueryRow(`SELECT
 coalesce((SELECT value FROM settings WHERE key='rank_scan'),'0')='1',
 CAST(coalesce((SELECT value FROM settings WHERE key='rank_next'),'0') AS INTEGER),
 coalesce((SELECT value FROM settings WHERE key='rank_message'),'')`).Scan(&state.Enabled, &state.Next, &state.Message)
	return state, err
}

func stopRanking(tx *sql.Tx, reason string) error {
	if _, err := tx.Exec("UPDATE settings SET value='0' WHERE key='rank_scan'"); err != nil {
		return err
	}
	_, err := tx.Exec("INSERT OR REPLACE INTO settings VALUES('rank_message',?)", reason)
	return err
}

func (a *app) setRanking(ctx context.Context, enabled bool) error {
	a.tasks.Lock()
	defer a.tasks.Unlock()
	return a.tx(ctx, func(tx *sql.Tx) error {
		value, message := "0", "热门榜自动扫描已关闭"
		if enabled {
			value, message = "1", "等待获取综合排行榜"
		}
		if _, err := tx.Exec("INSERT OR REPLACE INTO settings VALUES('rank_scan',?),('rank_next','0'),('rank_message',?)", value, message); err != nil {
			return err
		}
		return audit(tx, "设置热门榜自动扫描", message)
	})
}

func rankingSlots(db interface{ QueryRow(string, ...any) *sql.Row }) (int, error) {
	var workers, pending int
	var batchActive bool
	err := db.QueryRow(`SELECT
   CAST(coalesce((SELECT value FROM settings WHERE key='workers'),'2') AS INTEGER),
   count(*),coalesce(max(origin='ranking'),0)
   FROM scan_tasks WHERE status IN ('queued','running')`).Scan(&workers, &pending, &batchActive)
	if err != nil || batchActive {
		return 0, err
	}
	return max(0, workers-pending), nil
}

func (a *app) pollRanking(ctx context.Context) error {
	state, err := a.rankingStatus()
	if err != nil || !state.Enabled {
		return err
	}
	slots, err := rankingSlots(a.db)
	if err != nil || slots == 0 {
		return err
	}
	var videos []video
	fresh := state.Next <= now()
	var remoteErr error
	if fresh {
		var remote struct {
			List []remoteVideo `json:"list"`
		}
		_, credentials, err := a.session()
		if err != nil {
			return err
		}
		remoteErr = a.b.read(ctx, credentials, a.interval(800), "/x/web-interface/ranking/v2", url.Values{"rid": {"0"}, "type": {"all"}}, &remote)
		videos = scanVideos(remote.List)
		if remoteErr == nil && len(videos) == 0 {
			remoteErr = errors.New("综合排行榜未返回有效视频")
		}
	} else {
		var raw string
		err = a.db.QueryRow("SELECT value FROM settings WHERE key='rank_cache'").Scan(&raw)
		if errors.Is(err, sql.ErrNoRows) || raw == "" {
			return nil
		}
		if err != nil {
			return err
		}
		if err = json.Unmarshal([]byte(raw), &videos); err != nil {
			return err
		}
	}
	if ctx.Err() != nil {
		return ctx.Err()
	}
	a.tasks.Lock()
	defer a.tasks.Unlock()
	return a.tx(ctx, func(tx *sql.Tx) error {
		var enabled bool
		if err := tx.QueryRow("SELECT value='1' FROM settings WHERE key='rank_scan'").Scan(&enabled); err != nil || !enabled {
			return err
		}
		if risk(remoteErr) {
			message := "平台限制请求，热门榜自动扫描已停用：" + remoteErr.Error()
			if err := stopRanking(tx, message); err != nil {
				return err
			}
			return audit(tx, "热门榜自动扫描暂停", message)
		}
		if fresh {
			if _, err := tx.Exec("INSERT OR REPLACE INTO settings VALUES('rank_next',?)", now()+rankingInterval); err != nil {
				return err
			}
		}
		slots, err := rankingSlots(tx)
		if err != nil {
			return err
		}
		var next []video
		seen := make(map[int64]bool)
		remaining := make([]video, 0, len(videos))
		for _, v := range videos {
			if seen[v.AID] {
				continue
			}
			seen[v.AID] = true
			var exists bool
			if err := tx.QueryRow("SELECT EXISTS(SELECT 1 FROM scan_tasks WHERE aid=?)", v.AID).Scan(&exists); err != nil {
				return err
			}
			if exists {
				continue
			}
			if len(next) < slots {
				next = append(next, v)
			} else {
				remaining = append(remaining, v)
			}
		}
		added, err := queueVideos(tx, next, "ranking")
		if err != nil {
			return err
		}
		cache := ""
		if len(remaining) > 0 {
			data, err := json.Marshal(remaining)
			if err != nil {
				return err
			}
			cache = string(data)
		}
		message := "当前榜单没有待扫描的新视频"
		if added > 0 {
			message = fmt.Sprintf("按综合榜顺序加入 %d 个任务", added)
		}
		if slots == 0 && len(remaining) > 0 {
			message = "等待空闲扫描名额"
		}
		if remoteErr != nil {
			message = "读取综合排行榜失败：" + remoteErr.Error()
		}
		if _, err := tx.Exec("INSERT OR REPLACE INTO settings VALUES('rank_cache',?),('rank_message',?)", cache, message); err != nil {
			return err
		}
		return audit(tx, "更新综合榜扫描队列", message)
	})
}
