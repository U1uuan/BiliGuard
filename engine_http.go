package main

import (
	"database/sql"
	"errors"
	"net/http"
	"strconv"
)

func loadDetectionProfile(q interface{ QueryRow(string, ...any) *sql.Row }, mid int64, sample *detectionSample) error {
	var level, verify, vip *int
	err := q.QueryRow("SELECT level,verify,vip FROM detection_profiles WHERE mid=?", mid).Scan(&level, &verify, &vip)
	if errors.Is(err, sql.ErrNoRows) {
		return nil
	}
	if err != nil {
		return err
	}
	if sample.Level == nil {
		sample.Level = level
	}
	if sample.Verify == nil {
		sample.Verify = verify
	}
	if sample.VIP == nil {
		sample.VIP = vip
	}
	return nil
}
func saveDetectionMeta(tx *sql.Tx, rpid int64, e evidence) error {
	_, err := tx.Exec(`INSERT INTO detection_meta(rpid,version,mode,score,filter_hit) VALUES(?,?,?,?,'')
 ON CONFLICT(rpid) DO UPDATE SET version=excluded.version,mode=excluded.mode,score=excluded.score,filter_hit=''`, rpid, e.Version, e.Mode, e.Offline.Score)
	return err
}

func (a *app) detectorSettings(w http.ResponseWriter, _ *http.Request) error {
	version, cfg, err := loadRuleConfiguration(a.db)
	if err != nil {
		return err
	}
	return send(w, map[string]any{"version": version, "source": cleanerSource, "commit": cleanerRevision,
		"threshold": cfg.Threshold, "config": cfg, "rules": engineCatalog()})
}

func (a *app) debugStoredComment(w http.ResponseWriter, r *http.Request) error {
	id, err := strconv.ParseInt(r.PathValue("id"), 10, 64)
	if err != nil || id <= 0 {
		return errors.New("评论 ID 无效")
	}
	var sample detectionSample
	if err = a.db.QueryRow(`SELECT c.body,CAST(c.mid AS TEXT),v.bvid,c.posted,c.root<>0,u.name,coalesce(p.signature,'')
 FROM comments c JOIN videos v USING(aid) JOIN users u USING(mid) LEFT JOIN user_profiles p USING(mid) WHERE c.rpid=?`, id).Scan(
		&sample.Text, &sample.MID, &sample.Video, &sample.Posted, &sample.IsReply, &sample.Nickname, &sample.Signature); err != nil {
		return err
	}
	sample.CommentID = num(id)
	return send(w, sample)
}
