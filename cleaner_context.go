package main

import (
	"database/sql"
	"regexp"
	"strconv"
	"strings"
)

var (
	cleanerReply   = regexp.MustCompile(jsPattern(`^回复\s*@([^\s:：]{1,24})\s*[:：]?\s*([\s\S]*)$`, ""))
	cleanerCallout = regexp.MustCompile(jsPattern(`大?肥鱼|肥鲸|人机|鱼小弟|回去干活|回家吃白饭|是\s*(?:AI|ai|bot|机器人)|(?:AI|ai|bot|机器人)(?:吧|吗|是吧|无疑|实锤)|别刷了|又是你|ds\s*味|deepseek\s*味`, "i"))
)

type cleanerPage struct {
	isUP     bool
	comments []detectionSample
}
type cleanerAccount struct {
	mid          int64
	sample       detectionSample
	pages        map[int64]*cleanerPage
	fingerprints []commentFingerprint
}
type cleanerEvaluation struct {
	tx       *sql.Tx
	version  int64
	config   ruleConfiguration
	callouts map[int64]map[int64]int
}

func newCleanerEvaluation(tx *sql.Tx) (*cleanerEvaluation, error) {
	version, config, err := loadRuleConfiguration(tx)
	if err != nil {
		return nil, err
	}
	return &cleanerEvaluation{tx: tx, version: version, config: config, callouts: make(map[int64]map[int64]int)}, nil
}

func (d *cleanerEvaluation) loadAccount(mid int64, sample detectionSample) (cleanerAccount, error) {
	a := cleanerAccount{mid: mid, sample: sample, pages: make(map[int64]*cleanerPage)}
	if mid <= 0 {
		return a, nil
	}
	var name, sign string
	err := d.tx.QueryRow(`SELECT u.name,coalesce(p.signature,'') FROM users u LEFT JOIN user_profiles p USING(mid) WHERE mid=?`, mid).Scan(&name, &sign)
	if err != nil && err != sql.ErrNoRows {
		return a, err
	}
	if a.sample.Nickname == "" {
		a.sample.Nickname = name
	}
	if a.sample.Signature == "" {
		a.sample.Signature = sign
	}
	if err = loadDetectionProfile(d.tx, mid, &a.sample); err != nil {
		return a, err
	}
	if d.config.Avatar && a.sample.AvatarBlue == nil {
		err = d.tx.QueryRow("SELECT av.blue FROM detection_avatars av JOIN users u USING(mid) WHERE av.mid=? AND av.face=u.face", mid).Scan(&a.sample.AvatarBlue)
		if err != nil && err != sql.ErrNoRows {
			return a, err
		}
	}
	rows, err := d.tx.Query(`SELECT c.aid,CAST(c.rpid AS TEXT),c.body,c.root<>0,v.mid=c.mid
 FROM comments c JOIN videos v USING(aid) WHERE c.mid=? ORDER BY c.aid,c.rpid`, mid)
	if err != nil {
		return a, err
	}
	defer rows.Close()
	for rows.Next() {
		var aid int64
		var c detectionSample
		var isUP bool
		if err = rows.Scan(&aid, &c.CommentID, &c.Text, &c.IsReply, &isUP); err != nil {
			return a, err
		}
		if p := a.pages[aid]; p != nil {
			p.comments = append(p.comments, c)
		} else {
			a.pages[aid] = &cleanerPage{isUP: isUP, comments: []detectionSample{c}}
		}
	}
	err = rows.Err()
	rows.Close()
	if err == nil && d.config.Fingerprints {
		a.fingerprints, err = loadFingerprints(d.tx, mid)
	}
	return a, err
}

func (d *cleanerEvaluation) pageCallouts(aid int64) (map[int64]int, error) {
	if counts, ok := d.callouts[aid]; ok {
		return counts, nil
	}
	counts := make(map[int64]int)
	rows, err := d.tx.Query(`WITH targets AS (
 SELECT c.mid author,CASE WHEN x.target_name='' THEN root.mid ELSE (
 SELECT named.mid FROM users u JOIN comments named ON named.mid=u.mid AND named.aid=x.aid
 WHERE u.name=x.target_name ORDER BY named.rpid DESC LIMIT 1) END AS target
 FROM cleaner_callout_replies x JOIN comments c ON c.rpid=x.rpid
 LEFT JOIN comments root ON root.rpid=c.root AND root.aid=c.aid WHERE x.aid=?
 ) SELECT target,count(DISTINCT author) FROM targets WHERE target<>author GROUP BY target`, aid)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	for rows.Next() {
		var mid int64
		var count int
		if err := rows.Scan(&mid, &count); err != nil {
			return nil, err
		}
		counts[mid] = count
	}
	if err := rows.Err(); err != nil {
		return nil, err
	}
	d.callouts[aid] = counts
	return counts, nil
}

func indexCallout(tx *sql.Tx, rpid, aid int64, body string) error {
	text := cleanerInvisible.Replace(body)
	target := ""
	if m := cleanerReply.FindStringSubmatch(text); m != nil {
		target, text = m[1], m[2]
	}
	if !cleanerCallout.MatchString(text) {
		return nil
	}
	_, err := tx.Exec("INSERT INTO cleaner_callout_replies VALUES(?,?,?)", rpid, aid, target)
	return err
}

func seedCleanerCallouts(tx *sql.Tx) error {
	var seeded bool
	if err := tx.QueryRow("SELECT EXISTS(SELECT 1 FROM settings WHERE key='cleaner_callouts_indexed')").Scan(&seeded); err != nil || seeded {
		return err
	}
	type reply struct {
		rpid, aid int64
		body      string
	}
	var cursor int64
	for {
		rows, err := tx.Query("SELECT rpid,aid,body FROM comments WHERE root<>0 AND rpid>? ORDER BY rpid LIMIT 512", cursor)
		if err != nil {
			return err
		}
		var batch []reply
		for rows.Next() {
			var r reply
			if err = rows.Scan(&r.rpid, &r.aid, &r.body); err != nil {
				rows.Close()
				return err
			}
			batch = append(batch, r)
		}
		err = rows.Err()
		rows.Close()
		if err != nil {
			return err
		}
		if len(batch) == 0 {
			break
		}
		for _, r := range batch {
			if err = indexCallout(tx, r.rpid, r.aid, r.body); err != nil {
				return err
			}
		}
		cursor = batch[len(batch)-1].rpid
	}
	_, err := tx.Exec("INSERT INTO settings VALUES('cleaner_callouts_indexed','1')")
	return err
}

func (d *cleanerEvaluation) scoreAccount(a cleanerAccount) (map[int64]sourceScore, error) {
	scores := make(map[int64]sourceScore, len(a.pages))
	rawHits := 0
	repeated := repeatedFingerprints(a.fingerprints)
	for aid, page := range a.pages {
		score, err := d.scoreRawPage(a.sample, a.mid, aid, page)
		if err != nil {
			return nil, err
		}
		if score.Raw >= d.config.Threshold {
			rawHits++
		}
		if repeated[aid] && score.Text >= 20 {
			score.total += 8
			score.Signals = append(score.Signals, scoreDetail{ID: "fingerprint", Label: "跨视频重复或高度相似的评论", Group: "history", Weight: 8})
		}
		scores[aid] = score
	}
	for aid, score := range scores {
		prior := rawHits
		if score.Raw >= d.config.Threshold {
			prior--
		}
		addCleanerPrior(&score, prior, d.config.disabled)
		scores[aid] = score
	}
	return scores, nil
}

func (d *cleanerEvaluation) scoreRawPage(sample detectionSample, mid, aid int64, page *cleanerPage) (sourceScore, error) {
	cleanerCtx := cleanerContext{isUP: page.isUP}
	if aid != 0 && mid > 0 {
		callouts, err := d.pageCallouts(aid)
		if err != nil {
			return sourceScore{}, err
		}
		cleanerCtx.calledOut = callouts[mid]
	}
	sample.Text, sample.IsReply = page.comments[0].Text, page.comments[0].IsReply
	other := make([]detectionSample, 0, len(page.comments)-1)
	for i, c := range page.comments {
		if !c.IsReply {
			cleanerCtx.topCount++
		}
		if i > 0 {
			other = append(other, detectionSample{Text: c.Text, IsReply: c.IsReply, Nickname: sample.Nickname})
		}
	}
	return evaluateCleaner(sample, other, cleanerCtx, d.config), nil
}

func (d *cleanerEvaluation) debugSample(sample detectionSample) (evidence, error) {
	mid, _ := strconv.ParseInt(sample.MID, 10, 64)
	a, err := d.loadAccount(mid, sample)
	if err != nil {
		return evidence{}, err
	}
	var aid int64
	if strings.HasPrefix(sample.Video, "动态 ") {
		if id, err := strconv.ParseInt(strings.TrimPrefix(sample.Video, "动态 "), 10, 64); err == nil && id > 0 {
			aid = -id
		}
	} else if key, ok := videoKey(sample.Video); ok {
		val := key.Get("aid")
		if val != "" {
			aid, _ = strconv.ParseInt(val, 10, 64)
		} else if err = d.tx.QueryRow("SELECT aid FROM videos WHERE bvid=?", key.Get("bvid")).Scan(&aid); err != nil && err != sql.ErrNoRows {
			return evidence{}, err
		}
	}
	page := a.pages[aid]
	if page == nil {
		page = &cleanerPage{isUP: sample.IsUP}
		a.pages[aid] = page
	}
	found := false
	for i, c := range page.comments {
		if c.CommentID == sample.CommentID {
			page.comments[i] = sample
			found = true
			break
		}
	}
	if !found {
		page.comments = append(page.comments, sample)
	}
	for _, h := range sample.History {
		var historyID int64
		switch {
		case h.Video == sample.Video || h.Video == "":
			historyID = aid
		default:
			historyID, _ = strconv.ParseInt(h.Video, 10, 64)
			if historyID <= 0 {
				continue
			}
		}
		p := a.pages[historyID]
		if p == nil {
			p = &cleanerPage{}
			a.pages[historyID] = p
		}
		p.comments = append(p.comments, detectionSample{Text: h.Text, IsReply: h.IsReply})
	}
	scores, err := d.scoreAccount(a)
	if err != nil {
		return evidence{}, err
	}
	return cleanerEvidence(d.version, sample.Text, scores[aid]), nil
}
