package main

import (
	"encoding/json"
	"errors"
	"net/http"
	"strconv"
)

func blackSyncKey(owner int64) string { return "black_sync_" + num(owner) }

func (a *app) detectionReasons(w http.ResponseWriter, r *http.Request) error {
	mid, _ := strconv.ParseInt(r.URL.Query().Get("mid"), 10, 64)
	rows, err := a.query(`WITH reasons AS (
 SELECT d.rpid, 'rule:' || rule.value AS key, rule.value AS label
 FROM detection_results d JOIN comments c USING(rpid) LEFT JOIN detection_meta m ON m.rpid=d.rpid, json_each(d.rules) rule
 WHERE (?=0 OR c.mid=?) AND rule.type='text' AND (coalesce(m.version,0)<>(SELECT max(id) FROM detection_versions))=?
 UNION ALL
 SELECT d.rpid,'none:' || d.class AS key,
 CASE d.class WHEN 'UNCERTAIN' THEN '待判定 · 无命中理由'
 WHEN 'HUMAN_ORIGINAL' THEN '未发现足够线索' ELSE '无规则记录' END AS label
 FROM detection_results d JOIN comments c USING(rpid) LEFT JOIN detection_meta m ON m.rpid=d.rpid
 WHERE (?=0 OR c.mid=?) AND json_array_length(d.rules)=0 AND (coalesce(m.version,0)<>(SELECT max(id) FROM detection_versions))=?
 )
 SELECT key,label,count(DISTINCT rpid) count FROM reasons GROUP BY key,label ORDER BY count DESC,label`, mid, mid, r.URL.Query().Get("legacy") == "1", mid, mid, r.URL.Query().Get("legacy") == "1")
	if err != nil {
		return err
	}
	return send(w, rows)
}

func (a *app) detections(w http.ResponseWriter, r *http.Request, owner, mid int64, offset int) error {
	q := r.URL.Query()
	verdict, block := q.Get("verdict"), q.Get("block")
	switch verdict {
	case "", confirmed, likely, human, uncertain, "WEAK_MATCH", "NO_EVIDENCE":
	default:
		return errors.New("判定分类无效")
	}
	switch block {
	case "", "blocked", "unblocked", "unknown":
	default:
		return errors.New("拉黑状态无效")
	}
	reasons := q["reason"]
	if len(reasons) > 50 {
		return errors.New("一次最多筛选 50 项理由")
	}
	for _, reason := range reasons {
		if len(reason) > 500 {
			return errors.New("判定理由过长")
		}
	}
	selected, err := json.Marshal(reasons)
	if err != nil {
		return err
	}
	lastSync := a.integer(blackSyncKey(owner), 0)
	query := `WITH detected AS (
 SELECT CAST(c.rpid AS TEXT) rpid,CAST(c.mid AS TEXT) mid,u.name,v.bvid,v.title,c.body,c.posted,d.class,
 d.rules,d.keywords,d.reason,d.detected,d.rpid AS comment_id,
 coalesce(meta.version,0) rule_version, coalesce(meta.version,0)<>(SELECT max(id) FROM detection_versions) stale,
 meta.score,coalesce(meta.filter_hit,'') filter_hit,
 CASE WHEN EXISTS(SELECT 1 FROM account_actions ac WHERE ac.owner=? AND ac.mid=c.mid
  AND ac.status IN ('pending','unknown') AND ac.time>=?) THEN 'unknown'
 WHEN b.mid IS NOT NULL THEN 'blocked' WHEN ?>0 OR EXISTS(
  SELECT 1 FROM account_actions ac WHERE ac.owner=? AND ac.mid=c.mid AND ac.action='unblock' AND ac.status='verified'
 ) THEN 'unblocked' ELSE 'unknown' END AS block_state,
 CASE WHEN ?>0 AND c.mid=? THEN 'self'
  WHEN EXISTS(SELECT 1 FROM follow_whitelist WHERE owner=? AND mid=c.mid) THEN 'follow'
  WHEN EXISTS(SELECT 1 FROM manual_whitelist WHERE owner=? AND mid=c.mid) THEN 'manual'
  WHEN EXISTS(SELECT 1 FROM unblock_protection WHERE owner=? AND mid=c.mid AND until>?) THEN 'protected'
  ELSE '' END AS protection
 FROM detection_results d JOIN comments c USING(rpid) JOIN videos v USING(aid) JOIN users u USING(mid)
 LEFT JOIN detection_meta meta ON meta.rpid=d.rpid
 LEFT JOIN remote_blacklist b ON b.owner=? AND b.mid=c.mid
 WHERE (?=0 OR c.mid=?) AND (?='' OR d.class=?)
 )
 SELECT rpid,mid,name,bvid,title,body,posted,class,rules,keywords,reason,detected,block_state,protection,rule_version,stale,score,filter_hit,comment_id
 FROM detected d WHERE stale=? AND (?='' OR block_state=?)
 AND (?=0 OR EXISTS(SELECT 1 FROM json_each(?) picked
  WHERE (json_array_length(d.rules)=0 AND picked.value='none:'||d.class)
  OR EXISTS(SELECT 1 FROM json_each(d.rules) rule WHERE picked.value='rule:'||rule.value)))`
	args := []any{owner, lastSync, lastSync, owner, owner, owner, owner, owner, owner, now(), owner, mid, mid, verdict, verdict, q.Get("legacy") == "1", block, block, len(reasons), string(selected)}
	query, args = listSearch(r, "SELECT * FROM ("+query+")", args, []string{"mid", "name", "bvid", "rpid", "body", "title", "reason"})
	if q.Get("selection") == "1" {
		return a.writeDetectionSelection(w, r, owner, query, args)
	}
	order := "detected DESC,comment_id DESC"
	if q.Get("sort") == "score" {
		order = "score DESC," + order
	}
	return a.sendList(w, r, query, order, args, offset)
}

func (a *app) writeDetectionSelection(w http.ResponseWriter, r *http.Request, owner int64, query string, args []any) error {
	if owner <= 0 || r.URL.Query().Get("owner") != num(owner) || a.expired.Load() {
		return errors.New("请确认当前登录账号")
	}
	rows, err := a.query("SELECT DISTINCT mid FROM ("+query+") WHERE stale=0 AND protection='' AND block_state<>'blocked' ORDER BY mid", args...)
	if err != nil {
		return err
	}
	ids := make([]string, 0, len(rows))
	for _, row := range rows {
		ids = append(ids, row["mid"].(string))
	}
	return send(w, ids)
}
