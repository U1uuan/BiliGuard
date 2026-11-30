package main

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"net/http"
)

func blackRotationKey(owner int64) string { return "black_rotation_" + num(owner) }

func (a *app) checkBlockProtection(owner, mid int64) error {
	state := a.followStatus(owner)
	if !state.Complete {
		return errors.New("关注白名单不可用：" + state.Error)
	}
	var protected bool
	err := a.db.QueryRow(`SELECT EXISTS(SELECT 1 FROM manual_whitelist WHERE owner=? AND mid=?)
 OR EXISTS(SELECT 1 FROM follow_whitelist WHERE owner=? AND mid=?)
 OR EXISTS(SELECT 1 FROM unblock_protection WHERE owner=? AND mid=? AND until>?)`,
		owner, mid, owner, mid, owner, mid, now()).Scan(&protected)
	if err != nil {
		return errors.New("无法读取保护名单")
	}
	if protected {
		return errors.New("账号处于白名单或保护期")
	}
	return nil
}

func (a *app) eligibleAutoBlock(owner, mid int64) bool {
	var eligible bool
	err := a.db.QueryRow(`SELECT EXISTS(SELECT 1 FROM blacklist_candidates c JOIN comments co USING(mid)
 JOIN detection_results d USING(rpid) JOIN detection_meta dm USING(rpid) WHERE c.mid=? AND c.active=1
 AND d.class IN ('AI_CONFIRMED','AI_LIKELY') AND dm.version=(SELECT max(id) FROM detection_versions)
 AND NOT EXISTS(SELECT 1 FROM candidate_reviews r WHERE r.owner=? AND r.mid=c.mid)
 AND NOT EXISTS(SELECT 1 FROM account_actions WHERE owner=? AND mid=? AND action='unblock' AND auto=1 AND status='verified'))`, mid, owner, owner, mid).Scan(&eligible)
	return err == nil && eligible
}

func (a *app) freeBlacklistSlotLocked(ctx context.Context, owner, target int64, automatic bool) (int64, error) {
	n, c, err := a.session()
	if err != nil || !n.Logged || a.expired.Load() || n.MID != owner {
		return 0, errors.New("登录账号不可用或已变更")
	}
	age := now() - int64(a.integer(blackSyncKey(owner), 0))
	if age < 0 || age > 60 {
		err = a.syncBlackLocked(ctx, owner, c)
	}
	if err != nil {
		if risk(err) {
			a.autoArmed.Store(false)
		}
		return 0, fmt.Errorf("无法同步完整黑名单：%w", err)
	}
	var oldest int64
	err = a.db.QueryRowContext(ctx, `SELECT b.mid FROM remote_blacklist b
 WHERE b.owner=? AND b.mid<>? AND b.mid<>? AND b.since>0
 AND NOT EXISTS(SELECT 1 FROM blacklist_retention r WHERE r.owner=b.owner AND r.mid=b.mid)
 AND NOT EXISTS(SELECT 1 FROM account_actions ac WHERE ac.owner=b.owner AND ac.mid=b.mid AND ac.status IN ('unknown','pending'))
 ORDER BY b.since,b.mid LIMIT 1`, owner, owner, target).Scan(&oldest)
	if errors.Is(err, sql.ErrNoRows) {
		return 0, errors.New("没有可自动取消拉黑且拉黑时间已知的账号")
	}
	if err != nil {
		return 0, err
	}
	if err = a.checkBlockProtection(owner, target); err != nil {
		return 0, err
	}
	if automatic && (!a.autoArmed.Load() || !a.eligibleAutoBlock(owner, target)) {
		return 0, errors.New("目标账号已离开当前自动拉黑候选")
	}
	attr, err := a.b.relation(ctx, c, a.interval(800), target)
	if err != nil {
		if risk(err) {
			a.autoArmed.Store(false)
		}
		if signedOut(err) {
			a.expired.Store(true)
		}
		return 0, fmt.Errorf("目标账号实时关系核验失败：%w", err)
	}
	if attr != 0 {
		return 0, errors.New("目标账号的实时关系已变化")
	}
	result := a.changeRelationLocked(ctx, owner, oldest, "unblock", false, true)
	if result.Status != "verified" {
		_, _ = a.db.Exec("DELETE FROM settings WHERE key=?", blackSyncKey(owner))
		return 0, fmt.Errorf("无法核验 MID %d 已取消拉黑：%s", oldest, result.Detail)
	}
	return oldest, nil
}

func (a *app) setBlacklistRetention(w http.ResponseWriter, r *http.Request) error {
	var req struct {
		Owner  string   `json:"owner"`
		MID    string   `json:"mid"`
		MIDs   []string `json:"mids"`
		Retain *bool    `json:"retain"`
	}
	if err := decode(w, r, &req); err != nil {
		return err
	}
	if req.MID != "" {
		req.MIDs = append(req.MIDs, req.MID)
	}
	ids, err := protectionIDs(req.MIDs)
	if err != nil || req.Retain == nil {
		return errors.New("保留拉黑设置无效")
	}
	a.accounts.Lock()
	defer a.accounts.Unlock()
	n, _, err := a.session()
	if err != nil || !n.Logged || a.expired.Load() {
		return errors.New("请先登录")
	}
	if req.Owner != "" && req.Owner != num(n.MID) {
		return errors.New("登录账号已变更，请重新选择名单")
	}
	err = a.tx(r.Context(), func(tx *sql.Tx) error {
		if !*req.Retain {
			if _, err := tx.Exec("DELETE FROM blacklist_retention WHERE owner=? AND mid IN (SELECT value FROM json_each(?))", n.MID, ids); err != nil {
				return err
			}
			return audit(tx, "移出保留拉黑名单", ids)
		}
		var missing bool
		if err := tx.QueryRow(`SELECT EXISTS(SELECT 1 FROM json_each(?) ids WHERE NOT EXISTS(
 SELECT 1 FROM remote_blacklist WHERE owner=? AND mid=ids.value))`, ids, n.MID).Scan(&missing); err != nil {
			return err
		}
		if missing {
			return errors.New("本地黑名单没有该账号，请先同步")
		}
		if _, err := tx.Exec("INSERT OR IGNORE INTO blacklist_retention SELECT ?,value FROM json_each(?)", n.MID, ids); err != nil {
			return err
		}
		return audit(tx, "加入保留拉黑名单", ids)
	})
	if err != nil {
		return err
	}
	return send(w, true)
}
