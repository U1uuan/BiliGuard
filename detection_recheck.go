package main

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"net/http"
	"strconv"
	"strings"
)

type recheckRequest struct {
	Video  string `json:"video"`
	MID    string `json:"mid"`
	Filter string `json:"filter"`
}
type recheckRun struct {
	ID      int64  `json:"id"`
	Version int64  `json:"version"`
	Total   int64  `json:"total"`
	Changed int64  `json:"changed"`
	Status  string `json:"status"`
}

const recheckFilter = `(?=0 OR c.mid=?) AND (?='' OR CAST(c.aid AS TEXT)=? OR v.bvid=?)
 AND (?='' OR (?='missed' AND (d.class IS NULL OR d.class IN ('HUMAN_ORIGINAL','NO_EVIDENCE','WEAK_MATCH')))
 OR (?='uncertain' AND d.class='UNCERTAIN'))`

func (a *app) runView(w http.ResponseWriter, id int64, offset int) error {
	if id == 0 {
		if err := a.db.QueryRow("SELECT coalesce(max(id),0) FROM detection_runs WHERE version=(SELECT max(id) FROM detection_versions)").Scan(&id); err != nil {
			return err
		}
	}
	if id == 0 {
		return send(w, nil)
	}
	var run recheckRun
	if err := a.db.QueryRow("SELECT id,version,processed,changed,status FROM detection_runs WHERE id=?", id).Scan(&run.ID, &run.Version, &run.Total, &run.Changed, &run.Status); err != nil {
		return err
	}
	diffs, err := a.query(`SELECT CAST(p.rpid AS TEXT) rpid,CAST(c.mid AS TEXT) mid, p.previous, p.class, p.score, p.reason
 FROM detection_preview p JOIN comments c USING(rpid) WHERE run=? AND previous<>class ORDER BY p.rpid LIMIT 50 OFFSET ?`, id, offset)
	if err != nil {
		return err
	}
	var added, removed int
	if run.Status == "ready" || run.Status == "applied" {
		if err = a.db.QueryRow(`SELECT
 coalesce(sum(previous NOT IN ('AI_CONFIRMED','AI_LIKELY') AND class IN ('AI_CONFIRMED','AI_LIKELY')),0),
 coalesce(sum(previous IN ('AI_CONFIRMED','AI_LIKELY') AND class NOT IN ('AI_CONFIRMED','AI_LIKELY')),0)
 FROM detection_preview WHERE run=?`, id).Scan(&added, &removed); err != nil {
			return err
		}
	}
	return send(w, map[string]any{"run": run, "changes": diffs, "offset": offset, "added": added, "removed": removed})
}
func (a *app) viewRecheck(w http.ResponseWriter, r *http.Request) error {
	offset, _ := strconv.Atoi(r.URL.Query().Get("offset"))
	return a.runView(w, 0, max(0, offset))
}
func (a *app) beginRecheck(w http.ResponseWriter, r *http.Request) error {
	var req recheckRequest
	if err := decode(w, r, &req); err != nil {
		return err
	}
	if req.Filter != "" && req.Filter != "missed" && req.Filter != "uncertain" {
		return errors.New("复查分类无效")
	}
	mid := int64(0)
	if req.MID != "" {
		var err error
		mid, err = strconv.ParseInt(req.MID, 10, 64)
		if err != nil || mid <= 0 {
			return errors.New("账号 MID 无效")
		}
	}
	if req.Video != "" {
		if strings.HasPrefix(req.Video, "动态 ") {
			id, err := strconv.ParseInt(strings.TrimPrefix(req.Video, "动态 "), 10, 64)
			if err != nil || id <= 0 {
				return errors.New("动态编号无效")
			}
			req.Video = "动态 " + num(id)
		} else {
			key, ok := videoKey(req.Video)
			if !ok {
				return errors.New("请输入 BV、AV 号或“动态 编号”")
			}
			req.Video = key.Get("bvid")
			if req.Video == "" {
				req.Video = key.Get("aid")
			}
		}
	}
	a.accounts.Lock()
	defer a.accounts.Unlock()
	var id int64
	err := a.tx(r.Context(), func(tx *sql.Tx) error {
		activeVersion, err := detectionVersion(tx)
		if err != nil {
			return err
		}
		if _, err = tx.Exec("UPDATE detection_runs SET status='superseded' WHERE status IN ('running','ready')"); err != nil {
			return err
		}
		if _, err = tx.Exec("DELETE FROM detection_preview"); err != nil {
			return err
		}
		if _, err = tx.Exec("INSERT OR REPLACE INTO settings VALUES('automatic','0')"); err != nil {
			return err
		}
		result, err := tx.Exec(`INSERT INTO detection_runs(version,video,mid,filter,last_rpid,created)
   SELECT ?,?,?,?,coalesce(max(rpid),0),? FROM comments`, activeVersion, req.Video, mid, req.Filter, now())
		if err != nil {
			return err
		}
		id, err = result.LastInsertId()
		if err != nil {
			return err
		}
		return audit(tx, "创建本地复查", num(id))
	})
	if err != nil {
		return err
	}
	a.autoArmed.Store(false)
	return a.runView(w, id, 0)
}
func (a *app) stepRecheck(w http.ResponseWriter, r *http.Request) error {
	id, err := strconv.ParseInt(r.PathValue("id"), 10, 64)
	if err != nil || id <= 0 {
		return errors.New("复查编号无效")
	}
	if err = a.previewBatch(r.Context(), id); err != nil {
		return err
	}
	return a.runView(w, id, 0)
}
func (a *app) previewBatch(ctx context.Context, id int64) error {
	return a.tx(ctx, func(tx *sql.Tx) error {
		var version, cursor, limit, mid int64
		var video, filter, status string
		err := tx.QueryRow("SELECT version,cursor,last_rpid,mid,video,filter,status FROM detection_runs WHERE id=?", id).Scan(&version, &cursor, &limit, &mid, &video, &filter, &status)
		if err != nil {
			return err
		}
		if status == "ready" || status == "applied" {
			return nil
		}
		if status != "running" {
			return errors.New("复查已被取代")
		}
		activeVersion, err := detectionVersion(tx)
		if err != nil {
			return err
		}
		if activeVersion != version {
			return errors.New("规则版本已改变，请重新创建复查")
		}
		rows, err := tx.QueryContext(ctx, `SELECT c.rpid,c.aid,c.mid,c.body,coalesce(d.class,'')
   FROM comments c JOIN videos v USING(aid) LEFT JOIN detection_results d USING(rpid)
   WHERE c.rpid>? AND c.rpid<=? AND `+recheckFilter+` ORDER BY c.rpid LIMIT 128`,
			cursor, limit, mid, mid, video, video, video, filter, filter, filter)
		if err != nil {
			return err
		}
		type item struct {
			id, aid, mid   int64
			body, previous string
		}
		var batch []item
		for rows.Next() {
			var x item
			if err = rows.Scan(&x.id, &x.aid, &x.mid, &x.body, &x.previous); err != nil {
				rows.Close()
				return err
			}
			batch = append(batch, x)
		}
		err = rows.Err()
		rows.Close()
		if err != nil {
			return err
		}
		if len(batch) == 0 {
			_, err = tx.Exec("UPDATE detection_runs SET status='ready' WHERE id=?", id)
			return err
		}
		d, err := newCleanerEvaluation(tx)
		if err != nil {
			return err
		}
		scores := make(map[int64]map[int64]sourceScore)
		changed := 0
		for _, x := range batch {
			if err = ctx.Err(); err != nil {
				return err
			}
			pages, ok := scores[x.mid]
			if !ok {
				account, e := d.loadAccount(x.mid, detectionSample{})
				if e != nil {
					return e
				}
				pages, e = d.scoreAccount(account)
				if e != nil {
					return e
				}
				scores[x.mid] = pages
			}
			result := cleanerEvidence(version, x.body, pages[x.aid])
			if result.Class != x.previous {
				changed++
			}
			names, _ := json.Marshal(result.Rules)
			keywords, _ := json.Marshal(result.Keywords)
			if _, err = tx.Exec("INSERT INTO detection_preview VALUES(?,?,?,?,?,?,?,?,?)", id, x.id, x.previous, result.Class, string(names), string(keywords), result.Reason, result.Offline.Score, ""); err != nil {
				return err
			}
		}
		_, err = tx.Exec("UPDATE detection_runs SET cursor=?,processed=processed+?,changed=changed+? WHERE id=?", batch[len(batch)-1].id, len(batch), changed, id)
		return err
	})
}
func (a *app) applyRecheck(w http.ResponseWriter, r *http.Request) error {
	id, err := strconv.ParseInt(r.PathValue("id"), 10, 64)
	if err != nil || id <= 0 {
		return errors.New("复查编号无效")
	}
	a.accounts.Lock()
	defer a.accounts.Unlock()
	err = a.tx(r.Context(), func(tx *sql.Tx) error {
		var version int64
		var status string
		if err := tx.QueryRow("SELECT version,status FROM detection_runs WHERE id=?", id).Scan(&version, &status); err != nil {
			return err
		}
		if status == "applied" {
			return nil
		}
		activeVersion, err := detectionVersion(tx)
		if err != nil {
			return err
		}
		if status != "ready" || activeVersion != version {
			return errors.New("请先完成当前规则版本的预览")
		}
		if _, err = tx.Exec("INSERT OR REPLACE INTO settings VALUES('automatic','0')"); err != nil {
			return err
		}
		if _, err = tx.Exec(`INSERT INTO detection_results(rpid,class,rules,keywords,reason,detected)
  SELECT rpid,class,rules,keywords,reason,? FROM detection_preview WHERE run=?
  ON CONFLICT(rpid) DO UPDATE SET class=excluded.class,rules=excluded.rules,keywords=excluded.keywords,reason=excluded.reason,detected=excluded.detected`, now(), id); err != nil {
			return err
		}
		if _, err = tx.Exec(`INSERT INTO detection_meta(rpid,version,mode,score,filter_hit)
  SELECT rpid,?,?,score,filter_hit FROM detection_preview WHERE run=?
  ON CONFLICT(rpid) DO UPDATE SET version=excluded.version,mode=excluded.mode,score=excluded.score,filter_hit=excluded.filter_hit`, version, cleanerMode, id); err != nil {
			return err
		}
		if _, err = tx.Exec(`INSERT INTO blacklist_candidates(mid,detected,active)
  SELECT DISTINCT c.mid,?,1 FROM detection_preview p JOIN comments c USING(rpid) WHERE p.run=? AND p.class IN ('AI_CONFIRMED','AI_LIKELY')
  ON CONFLICT(mid) DO UPDATE SET active=1`, now(), id); err != nil {
			return err
		}
		if _, err = tx.Exec(`UPDATE blacklist_candidates SET active=0 WHERE mid IN (
   SELECT DISTINCT c.mid FROM detection_preview p JOIN comments c USING(rpid) WHERE p.run=?
  ) AND NOT EXISTS(SELECT 1 FROM comments c JOIN detection_results d USING(rpid) JOIN detection_meta m USING(rpid)
   WHERE c.mid=blacklist_candidates.mid AND m.version=? AND d.class='AI_LIKELY')`, id, version); err != nil {
			return err
		}
		if _, err = tx.Exec("UPDATE detection_runs SET status='applied' WHERE id=?", id); err != nil {
			return err
		}
		return audit(tx, "应用本地复查结果", num(id))
	})
	if err != nil {
		return err
	}
	a.autoArmed.Store(false)
	return a.runView(w, id, 0)
}
