package main

import (
	"database/sql"
	"encoding/json"
	"strconv"
)

const confirmed = "AI_CONFIRMED" // historical classifications
const likely = "AI_LIKELY"
const human = "HUMAN_ORIGINAL" // historical classifications
const uncertain = "UNCERTAIN"

func recordComment(tx *sql.Tx, aid, root int64, c comment) (bool, error) {
	if _, err := tx.Exec(`INSERT INTO users VALUES(?,?,?) ON CONFLICT(mid) DO UPDATE SET name=coalesce(nullif(excluded.name,''),users.name),face=coalesce(nullif(excluded.face,''),users.face)`, c.MID, c.Member.Name, c.Member.Face); err != nil {
		return false, err
	}
	if _, err := tx.Exec(`INSERT INTO user_profiles VALUES(?,?,?) ON CONFLICT(mid) DO UPDATE SET signature=excluded.signature,updated=excluded.updated WHERE excluded.signature<>''`, c.MID, c.Member.Signature, now()); err != nil {
		return false, err
	}
	if c.Member.Level.Current != nil || c.Member.Official.Type != nil || c.Member.VIP.Status != nil {
		if _, err := tx.Exec(`INSERT INTO detection_profiles VALUES(?,?,?,?) ON CONFLICT(mid) DO UPDATE SET
			level=coalesce(excluded.level,level),verify=coalesce(excluded.verify,verify),vip=coalesce(excluded.vip,vip)`,
			c.MID, c.Member.Level.Current, c.Member.Official.Type, c.Member.VIP.Status); err != nil {
			return false, err
		}
	}
	r, err := tx.Exec("INSERT OR IGNORE INTO comments VALUES(?,?,?,?,?,?,?)", c.ID, aid, c.MID, root, c.Content.Message, cleanerInvisible.Replace(c.Content.Message), c.Posted)
	if err != nil {
		return false, err
	}
	count, err := r.RowsAffected()
	if err == nil && count != 0 && root != 0 {
		err = indexCallout(tx, c.ID, aid, c.Content.Message)
	}
	return count != 0, err
}

func saveDetection(tx *sql.Tx, id int64, e evidence) error {
	names, _ := json.Marshal(e.Rules)
	keys, _ := json.Marshal(e.Keywords)
	if _, err := tx.Exec(`INSERT INTO detection_results VALUES(?,?,?,?,?,?)
		ON CONFLICT(rpid) DO UPDATE SET class=excluded.class,rules=excluded.rules,keywords=excluded.keywords,reason=excluded.reason,detected=excluded.detected
		WHERE class<>excluded.class OR rules<>excluded.rules OR keywords<>excluded.keywords OR reason<>excluded.reason`,
		id, e.Class, string(names), string(keys), e.Reason, now()); err != nil {
		return err
	}
	return saveDetectionMeta(tx, id, e)
}

func reconsiderCandidate(tx *sql.Tx, mid, version int64) error {
	var valid bool
	if err := tx.QueryRow(`SELECT EXISTS(SELECT 1 FROM comments c JOIN detection_results d USING(rpid) JOIN detection_meta m USING(rpid)
 WHERE c.mid=? AND m.version=? AND d.class=?)`, mid, version, likely).Scan(&valid); err != nil {
		return err
	}
	if valid {
		_, err := tx.Exec(`INSERT INTO blacklist_candidates(mid,detected,active) VALUES(?,?,1)
 ON CONFLICT(mid) DO UPDATE SET active=1 WHERE active=0`, mid, now())
		return err
	}
	_, err := tx.Exec("UPDATE blacklist_candidates SET active=0 WHERE mid=?", mid)
	return err
}

func rescoreScanPage(tx *sql.Tx, aid int64, authors map[int64]bool, previous *map[int64]int) error {
	if len(authors) == 0 {
		return nil
	}
	d, err := newCleanerEvaluation(tx)
	if err != nil {
		return err
	}
	callouts, err := d.pageCallouts(aid)
	if err != nil {
		return err
	}
	for mid := range callouts {
		if callouts[mid] != (*previous)[mid] {
			authors[mid] = true
		}
	}
	for mid := range *previous {
		if callouts[mid] == 0 {
			authors[mid] = true
		}
	}
	*previous = callouts
	for mid := range authors {
		if err = d.rescoreAuthor(mid); err != nil {
			return err
		}
	}
	return nil
}

func (d *cleanerEvaluation) rescoreAuthor(mid int64) error {
	tx := d.tx
	data, err := d.loadAccount(mid, detectionSample{})
	if err != nil {
		return err
	}
	scores, err := d.scoreAccount(data)
	if err != nil {
		return err
	}
	for video, page := range data.pages {
		for _, c := range page.comments {
			id, _ := strconv.ParseInt(c.CommentID, 10, 64)
			if err = saveDetection(tx, id, cleanerEvidence(d.version, c.Text, scores[video])); err != nil {
				return err
			}
		}
	}
	return reconsiderCandidate(tx, mid, d.version)
}
