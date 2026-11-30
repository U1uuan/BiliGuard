package main

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"net/url"
	"time"
)

type followState struct {
	Status   string `json:"status"`
	Error    string `json:"error"`
	Expected int    `json:"expected"`
	Count    int    `json:"count"`
	Last     int64  `json:"last"`
	Complete bool   `json:"complete"`
}

func (a *app) followStatus(owner int64) followState {
	s := followState{Status: "等待同步"}
	if owner == 0 {
		return s
	}
	err := a.db.QueryRow("SELECT status,error,expected FROM follow_sync_runs WHERE owner=? ORDER BY id DESC LIMIT 1", owner).Scan(&s.Status, &s.Error, &s.Expected)
	if err != nil && !errors.Is(err, sql.ErrNoRows) {
		s.Status = "failed"
		s.Error = "无法读取同步状态"
	}
	if a.db.QueryRow("SELECT count(*) FROM follow_whitelist WHERE owner=?", owner).Scan(&s.Count) != nil {
		s.Status = "failed"
		s.Error = "无法读取白名单"
	}
	if a.db.QueryRow("SELECT coalesce(max(finished),0) FROM follow_sync_runs WHERE owner=? AND status='ok'", owner).Scan(&s.Last) != nil {
		s.Status = "failed"
		s.Error = "无法读取同步时间"
	}
	s.Complete = s.Status == "ok" && s.Expected == s.Count && s.Last > 0
	if msg := a.followError.Load(); msg != nil {
		s.Error = *msg
		s.Complete = false
		if s.Status == "ok" {
			s.Status = "stale"
		}
	}
	if s.Complete && now()-s.Last > int64(a.syncMinutes()*120) {
		s.Status = "stale"
		s.Error = "关注快照已过期"
		s.Complete = false
	}
	return s
}
func (a *app) syncMinutes() int { return a.integer("sync_minutes", 5) }
func (a *app) interval(timeDefault int) time.Duration {
	return time.Duration(a.integer("interval_ms", timeDefault)) * time.Millisecond
}

func (a *app) syncFollow(ctx context.Context, ignoreSchedule bool) error {
	a.accounts.Lock()
	defer a.accounts.Unlock()
	if !ignoreSchedule && time.Now().Before(a.nextFollow) {
		return nil
	}
	n, c, err := a.session()
	if err != nil {
		return err
	}
	if !n.Logged {
		return errors.New("请先登录")
	}
	interval := a.interval(800)
	cooldown := a.integer("unfollow_hours", 24)
	a.setFollowError("关注同步尚未通过完整性检查")
	var run int64
	err = a.tx(ctx, func(tx *sql.Tx) error {
		r, e := tx.Exec("INSERT INTO follow_sync_runs(owner,status,started) VALUES(?,'running',?)", n.MID, now())
		if e != nil {
			return e
		}
		run, e = r.LastInsertId()
		if e != nil {
			return e
		}
		return audit(tx, "关注同步开始", num(n.MID))
	})
	expected := 0
	if err == nil {
		var remote nav
		remote, err = a.b.identity(ctx, c, interval)
		if err == nil && (!remote.Logged || remote.MID != n.MID) {
			err = errors.New("当前登录账号校验失败")
		}
		var entries []profile
		if err == nil {
			entries, expected, err = a.b.snapshot(ctx, c, interval, n.MID, true)
		}
		if err == nil {
			err = a.tx(ctx, func(tx *sql.Tx) error {
				steps := []string{
					"CREATE TEMP TABLE IF NOT EXISTS follow_stage(mid INTEGER PRIMARY KEY,name TEXT,face TEXT,followed INTEGER)",
					"DELETE FROM follow_stage",
				}
				for _, q := range steps {
					if _, e := tx.Exec(q); e != nil {
						return e
					}
				}
				stmt, e := tx.Prepare("INSERT INTO follow_stage VALUES(?,?,?,?)")
				if e != nil {
					return e
				}
				defer stmt.Close()
				for _, p := range entries {
					if _, e = stmt.Exec(p.MID, p.Name, p.Face, p.Since); e != nil {
						return e
					}
				}
				if _, e = tx.Exec("INSERT OR REPLACE INTO unblock_protection SELECT owner,mid,'unfollow',? FROM follow_whitelist WHERE owner=? AND NOT EXISTS(SELECT 1 FROM follow_stage fs WHERE fs.mid=follow_whitelist.mid)", now()+int64(cooldown)*3600, n.MID); e != nil {
					return e
				}
				if _, e = tx.Exec("DELETE FROM follow_whitelist WHERE owner=?", n.MID); e != nil {
					return e
				}
				if _, e = tx.Exec("INSERT INTO follow_whitelist SELECT ?,mid,name,face,followed,? FROM follow_stage", n.MID, now()); e != nil {
					return e
				}
				if _, e = tx.Exec("DELETE FROM follow_stage"); e != nil {
					return e
				}
				if _, e = tx.Exec("UPDATE follow_sync_runs SET status='ok',expected=?,count=?,finished=? WHERE id=?", expected, len(entries), now(), run); e != nil {
					return e
				}
				return audit(tx, "关注同步完成", fmt.Sprintf("账号 %d，共 %d 人", n.MID, expected))
			})
		}
	}
	if err != nil {
		a.setFollowError(err.Error())
		a.autoArmed.Store(false)
		a.followFailures = min(a.followFailures+1, 5)
		a.nextFollow = time.Now().Add(time.Duration(a.syncMinutes()*(1<<a.followFailures)) * time.Minute)
		if signedOut(err) {
			a.expired.Store(true)
		}
		e := a.tx(context.Background(), func(tx *sql.Tx) error {
			if _, e := tx.Exec("UPDATE follow_sync_runs SET status='failed',expected=?,finished=?,error=? WHERE id=?", expected, now(), err.Error(), run); e != nil {
				return e
			}
			if _, e := tx.Exec("UPDATE settings SET value='0' WHERE key='automatic'"); e != nil {
				return e
			}
			return audit(tx, "关注同步失败", err.Error())
		})
		if e != nil {
			return fmt.Errorf("关注同步失败，且无法写入同步记录：%w", err)
		}
		return err
	}
	a.setFollowError("")
	a.expired.Store(false)
	a.followFailures = 0
	a.nextFollow = time.Now().Add(time.Duration(a.syncMinutes()) * time.Minute)
	return nil
}
func (a *app) syncBlack(ctx context.Context) error {
	a.accounts.Lock()
	defer a.accounts.Unlock()
	n, c, err := a.session()
	if err != nil {
		return err
	}
	if !n.Logged || a.expired.Load() {
		return errors.New("请先登录")
	}
	return a.syncBlackLocked(ctx, n.MID, c)
}

func (a *app) syncBlackLocked(ctx context.Context, owner int64, c credential) error {
	rows, _, err := a.b.snapshot(ctx, c, a.interval(800), owner, false)
	if err != nil {
		if signedOut(err) {
			a.expired.Store(true)
		}
		_ = audit(a.db, "黑名单同步失败", err.Error())
		return err
	}
	return a.tx(ctx, func(tx *sql.Tx) error {
		if _, e := tx.Exec("DELETE FROM remote_blacklist WHERE owner=?", owner); e != nil {
			return e
		}
		for _, p := range rows {
			if _, e := tx.Exec("INSERT INTO remote_blacklist VALUES(?,?,?,?,?)", owner, p.MID, p.Name, p.Face, p.Since); e != nil {
				return e
			}
		}
		if _, e := tx.Exec("INSERT OR REPLACE INTO settings VALUES(?,?)", blackSyncKey(owner), now()); e != nil {
			return e
		}
		return audit(tx, "黑名单同步完成", fmt.Sprintf("%d 人", len(rows)))
	})
}

type actionResult struct {
	MID       string `json:"mid"`
	Status    string `json:"status"`
	Detail    string `json:"detail"`
	stopBatch bool
	full      bool
}

func (a *app) changeRelation(ctx context.Context, owner, mid int64, action string, protect, automatic bool) actionResult {
	a.accounts.Lock()
	defer a.accounts.Unlock()
	result := a.changeRelationLocked(ctx, owner, mid, action, protect, automatic)
	if action != "block" || !result.full || result.Status == "verified" {
		return result
	}
	defer func() {
		if result.Status != "verified" {
			a.autoArmed.Store(false)
		}
	}()
	result.stopBatch = true
	if result.Status != "failed" || a.integer(blackRotationKey(owner), 0) != 1 || ctx.Err() != nil {
		return result
	}
	released, err := a.freeBlacklistSlotLocked(ctx, owner, mid, automatic)
	if err != nil {
		result.Detail += "；自动腾位停止：" + err.Error()
		return result
	}
	result = a.changeRelationLocked(ctx, owner, mid, action, protect, automatic)
	result.Detail = "已自动取消拉黑 MID " + num(released) + "；" + result.Detail
	result.stopBatch = result.stopBatch || result.Status != "verified"
	return result
}

func (a *app) changeRelationLocked(ctx context.Context, owner, mid int64, action string, protect, automatic bool) actionResult {
	result := actionResult{MID: num(mid), Status: "rejected"}
	n, c, err := a.session()
	reject := func(msg string) actionResult {
		result.Detail = msg
		if e := a.tx(context.Background(), func(tx *sql.Tx) error {
			if _, e := tx.Exec("INSERT INTO account_actions(owner,mid,action,status,detail,time,auto) VALUES(?,?,?,?,?,?,?)", owner, mid, action, result.Status, msg, now(), automatic); e != nil {
				return e
			}
			return audit(tx, "关系操作拒绝", num(mid)+" "+msg)
		}); e != nil {
			result.Detail += "；写入操作日志失败"
		}
		return result
	}
	if err != nil || !n.Logged || a.expired.Load() || n.MID != owner {
		return reject("登录账号不可用或已变更")
	}
	if mid <= 0 || mid == owner {
		return reject("禁止操作当前账号")
	}
	if automatic && action == "block" {
		if !a.autoArmed.Load() {
			return reject("自动拉黑未启用")
		}
		if !a.eligibleAutoBlock(owner, mid) {
			return reject("账号已离开当前候选名单或无法核验候选")
		}
	}
	var pendingID int64
	var pendingAction string
	err = a.db.QueryRow("SELECT id,action FROM account_actions WHERE owner=? AND mid=? AND status IN ('pending','unknown') ORDER BY id DESC LIMIT 1", owner, mid).Scan(&pendingID, &pendingAction)
	if err != nil && !errors.Is(err, sql.ErrNoRows) {
		return reject("无法读取上次操作状态")
	}
	if automatic && action == "unblock" {
		if pendingID != 0 {
			return reject("上次操作尚未核验")
		}
		var retained bool
		if err = a.db.QueryRow("SELECT EXISTS(SELECT 1 FROM blacklist_retention WHERE owner=? AND mid=?)", owner, mid).Scan(&retained); err != nil || retained {
			return reject("账号标为保留拉黑，或无法核验保留名单")
		}
	}
	if action == "block" && pendingID == 0 {
		if err = a.checkBlockProtection(owner, mid); err != nil {
			return reject(err.Error())
		}
	}
	interval := a.interval(800)
	ctx, release, err := a.b.reserve(ctx)
	if err != nil {
		return reject("关系操作已停止")
	}
	defer release()
	attr, err := a.b.relation(ctx, c, interval, mid)
	checkedAt := time.Now()
	if err != nil {
		if signedOut(err) {
			a.expired.Store(true)
			result.stopBatch = true
		}
		if risk(err) {
			a.autoArmed.Store(false)
			result.stopBatch = true
		}
		return reject("实时关系核验失败：" + err.Error())
	}
	if pendingID != 0 {
		status := "resolved"
		if pendingAction == "block" && attr == 128 || pendingAction == "unblock" && attr == 0 {
			status = "verified"
		}
		if attr != 0 && attr != 128 && attr != 2 && attr != 6 {
			return reject("上次操作状态仍未知")
		}
		if err = a.finishAction(pendingID, owner, mid, attr, status, "已查询实际关系，未重新提交"); err != nil {
			return reject("无法保存上次核验结果")
		}
		result.Status = status
		result.Detail = "已核验上次操作。如需发起新操作，请再次确认"
		return result
	}
	act, target := "5", 128
	if action == "unblock" {
		act, target = "6", 0
	}
	if attr == target {
		if automatic && action == "unblock" {
			return reject("实时关系已不是拉黑状态，需重新同步")
		}
		if protect && action == "unblock" {
			if err = a.tx(ctx, func(tx *sql.Tx) error {
				if _, e := tx.Exec("INSERT OR REPLACE INTO unblock_protection VALUES(?,?,'unblock',253402300799)", owner, mid); e != nil {
					return e
				}
				return audit(tx, "加入取消拉黑保护", num(mid))
			}); err != nil {
				return reject("无法保存取消拉黑保护")
			}
		}
		result.Status = "verified"
		result.Detail = "已处于目标关系状态"
		if err = a.finishAction(0, owner, mid, attr, result.Status, result.Detail); err != nil {
			return reject("无法保存核验结果")
		}
		return result
	}
	if action == "block" && attr != 0 || action == "unblock" && attr != 128 {
		return reject(fmt.Sprintf("实时关系属性 %d，操作已停止", attr))
	}
	var id int64
	if err = a.tx(ctx, func(tx *sql.Tx) error {
		r, e := tx.Exec("INSERT INTO account_actions(owner,mid,action,status,detail,time,auto) VALUES(?,?,?,'pending','已记录操作意图',?,?)", owner, mid, action, now(), automatic)
		if e != nil {
			return e
		}
		id, e = r.LastInsertId()
		if e != nil {
			return e
		}
		if protect && action == "unblock" {
			if _, e = tx.Exec("INSERT OR REPLACE INTO unblock_protection VALUES(?,?,'unblock',253402300799)", owner, mid); e != nil {
				return e
			}
		}
		if automatic && action == "unblock" {
			return audit(tx, "黑名单满额自动取消拉黑", num(mid))
		}
		return audit(tx, "提交关系操作", num(mid)+" "+action)
	}); err != nil {
		return reject("无法写入操作意图，操作已停止")
	}
	writeErr := a.b.modify(ctx, c, interval, mid, act, checkedAt.Add(interval+2*time.Second))
	result.full = action == "block" && blacklistFull(writeErr)
	if errors.Is(writeErr, errRelationCheckOld) {
		result.Status = "failed"
		result.Detail = writeErr.Error()
		if e := a.finishAction(id, owner, mid, -1, result.Status, result.Detail); e != nil {
			result.Status = "unknown"
			result.Detail += "；写入操作记录失败"
		}
		return result
	}
	verify, cancel := context.WithTimeout(context.WithoutCancel(ctx), 30*time.Second)
	defer cancel()
	if risk(writeErr) {
		a.autoArmed.Store(false)
		result.Status = "unknown"
		result.Detail = "平台限制请求，恢复后先核验真实关系"
		result.stopBatch = true
		if e := a.finishAction(id, owner, mid, -1, "unknown", writeErr.Error()); e != nil {
			result.Detail += "；写入操作记录失败"
		}
		return result
	}
	actual, verifyErr := a.b.relation(verify, c, interval, mid)
	if signedOut(writeErr) || signedOut(verifyErr) {
		a.expired.Store(true)
		result.stopBatch = true
	}
	if risk(verifyErr) {
		a.autoArmed.Store(false)
		result.stopBatch = true
	}
	result.Status = "unknown"
	result.Detail = "结果未知，重试时先查询实际关系"
	if verifyErr == nil {
		if actual == target {
			result.Status = "verified"
			result.Detail = "已验证真实关系"
		}
		var e apiError
		knownRejection := writeErr == nil || errors.As(writeErr, &e) && (e.code < 0 || e.code >= 400 && e.code < 500)
		if result.full && actual == 0 {
			result.Status = "failed"
			result.Detail = "B 站黑名单已满"
		}
		if knownRejection && (actual == attr || actual == 2 || actual == 6) {
			result.Status = "failed"
			result.Detail = fmt.Sprintf("操作未达到目标，实际关系属性 %d", actual)
		}
	}
	if writeErr != nil {
		result.Detail += "；" + writeErr.Error()
	}
	if verifyErr != nil {
		result.Detail += "；核验失败：" + verifyErr.Error()
	}
	if err = a.finishAction(id, owner, mid, actual, result.Status, result.Detail); err != nil {
		result.Status = "unknown"
		result.Detail = "无法写入核验结果，须重新查询实际关系"
	}
	return result
}
func (a *app) finishAction(id, owner, mid int64, attr int, status, detail string) error {
	return a.tx(context.Background(), func(tx *sql.Tx) error {
		if id != 0 {
			if _, e := tx.Exec("UPDATE account_actions SET status=?,detail=? WHERE id=?", status, detail, id); e != nil {
				return e
			}
		}
		if attr == 128 {
			if _, e := tx.Exec("INSERT OR IGNORE INTO remote_blacklist SELECT ?,?,coalesce((SELECT name FROM users WHERE mid=?),''),coalesce((SELECT face FROM users WHERE mid=?),''),?", owner, mid, mid, mid, now()); e != nil {
				return e
			}
		} else if attr == 0 || attr == 2 || attr == 6 {
			if _, e := tx.Exec(`INSERT INTO users(mid,name,face)
 SELECT mid,name,face FROM remote_blacklist WHERE owner=? AND mid=? AND trim(name)<>''
 ON CONFLICT(mid) DO UPDATE SET name=excluded.name WHERE trim(users.name)=''`, owner, mid); e != nil {
				return e
			}
			if _, e := tx.Exec("DELETE FROM remote_blacklist WHERE owner=? AND mid=?", owner, mid); e != nil {
				return e
			}
		}
		return audit(tx, "关系操作核验", num(mid)+" "+detail)
	})
}

type challenge struct {
	key   string
	until time.Time
}

func (a *app) newQR(ctx context.Context) (string, error) {
	a.accounts.Lock()
	defer a.accounts.Unlock()
	var r struct {
		Key string `json:"qrcode_key"`
		URL string `json:"url"`
	}
	_, err := a.b.request(ctx, credential{}, a.interval(800), a.b.passport, "/x/passport-login/web/qrcode/generate", nil, nil, &r)
	if err != nil {
		return "", err
	}
	u, err := url.Parse(r.URL)
	if err != nil || u.Scheme != "https" || (u.Host != "passport.bilibili.com" && u.Host != "account.bilibili.com") || r.Key == "" {
		return "", errors.New("扫码响应格式异常")
	}
	a.qr = challenge{key: r.Key, until: time.Now().Add(3 * time.Minute)}
	return r.URL, nil
}
func (a *app) pollQR(ctx context.Context) (string, error) {
	a.accounts.Lock()
	defer a.accounts.Unlock()
	if a.qr.key == "" || time.Now().After(a.qr.until) {
		return "expired", nil
	}
	var r struct {
		Code         *int   `json:"code"`
		RefreshToken string `json:"refresh_token"`
	}
	got, err := a.b.request(ctx, credential{}, a.interval(800), a.b.passport, "/x/passport-login/web/qrcode/poll", url.Values{"qrcode_key": {a.qr.key}}, nil, &r)
	if err != nil {
		return "", err
	}
	if r.Code == nil {
		return "", errors.New("扫码状态缺失")
	}
	switch *r.Code {
	case 86101:
		return "waiting", nil
	case 86090:
		return "scanned", nil
	case 86038:
		a.qr = challenge{}
		return "expired", nil
	case 0:
	default:
		return "", apiError{*r.Code}
	}
	c := credentialFromCookies(got)
	c.RefreshToken = r.RefreshToken
	a.qr = challenge{}
	if c.Session == "" || c.CSRF == "" {
		return "", errors.New("扫码成功但 B 站未返回完整会话")
	}
	n, err := a.b.identity(ctx, c, a.interval(800))
	if err != nil {
		return "", err
	}
	if !n.Logged || n.MID <= 0 || c.UID != "" && c.UID != num(n.MID) {
		return "", errors.New("扫码后登录身份核验失败")
	}
	c.UID = num(n.MID)
	if err = a.saveSession(ctx, n, c); err != nil {
		return "", err
	}
	a.authEpoch.Add(1)
	a.autoArmed.Store(false)
	a.setFollowError("新会话正在等待完整关注同步")
	a.cookieError.Store(nil)
	a.expired.Store(false)
	a.followFailures = 0
	a.nextFollow = time.Time{}
	a.wakeFollow()
	return "logged", nil
}
