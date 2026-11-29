package main

import (
	"database/sql"
	"regexp"
	"strconv"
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
	mid    int64
	sample detectionSample
	pages  map[int64]*cleanerPage
}
type cleanerEvaluation struct {
	tx       *sql.Tx
	version  int64
	callouts map[int64]map[int64]int
}

func newCleanerEvaluation(tx *sql.Tx) (*cleanerEvaluation, error) {
	version, err := detectionVersion(tx)
	if err != nil {
		return nil, err
	}
	return &cleanerEvaluation{tx: tx, version: version, callouts: make(map[int64]map[int64]int)}, nil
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
	return a, rows.Err()
}

func (d *cleanerEvaluation) pageCallouts(aid int64) (map[int64]int, error) {
	if counts, ok := d.callouts[aid]; ok {
		return counts, nil
	}
	var hasReplies bool
	if err := d.tx.QueryRow("SELECT EXISTS(SELECT 1 FROM comments WHERE aid=? AND root<>0)", aid).Scan(&hasReplies); err != nil {
		return nil, err
	}
	counts := make(map[int64]int)
	if hasReplies {
		rows, err := d.tx.Query(`SELECT c.rpid,c.mid,u.name,c.root,CASE WHEN c.root<>0 THEN c.body ELSE '' END
 FROM comments c JOIN users u USING(mid) WHERE c.aid=? ORDER BY c.rpid`, aid)
		if err != nil {
			return nil, err
		}
		defer rows.Close()
		type reply struct {
			mid, root int64
			text      string
		}
		var replies []reply
		byID := make(map[int64]int64)
		byName := make(map[string]int64)
		for rows.Next() {
			var c reply
			var id int64
			var name string
			if err = rows.Scan(&id, &c.mid, &name, &c.root, &c.text); err != nil {
				return nil, err
			}
			byID[id] = c.mid
			if name != "" {
				byName[name] = c.mid
			}
			if c.root != 0 {
				replies = append(replies, c)
			}
		}
		if err = rows.Err(); err != nil {
			return nil, err
		}
		distinct := make(map[[2]int64]bool)
		for _, c := range replies {
			target := byID[c.root]
			text := cleanerInvisible.Replace(c.text)
			if m := cleanerReply.FindStringSubmatch(text); m != nil {
				target, text = byName[m[1]], m[2]
			}
			pair := [2]int64{target, c.mid}
			if target != 0 && target != c.mid && !distinct[pair] && cleanerCallout.MatchString(text) {
				counts[target]++
				distinct[pair] = true
			}
		}
	}
	d.callouts[aid] = counts
	return counts, nil
}

func (d *cleanerEvaluation) scoreAccount(a cleanerAccount) (map[int64]sourceScore, error) {
	scores := make(map[int64]sourceScore, len(a.pages))
	rawHits := 0
	for aid, page := range a.pages {
		score, err := d.scoreRawPage(a.sample, a.mid, aid, page)
		if err != nil {
			return nil, err
		}
		if score.Raw >= cleanerThreshold {
			rawHits++
		}
		scores[aid] = score
	}
	for aid, score := range scores {
		prior := rawHits
		if score.Raw >= cleanerThreshold {
			prior--
		}
		addCleanerPrior(&score, prior)
		scores[aid] = score
	}
	return scores, nil
}

func (d *cleanerEvaluation) scoreRawPage(sample detectionSample, mid, aid int64, page *cleanerPage) (sourceScore, error) {
	cleanerCtx := cleanerContext{isUP: page.isUP}
	if aid > 0 && mid > 0 {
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
	return judgeCleaner(sample, other, cleanerCtx), nil
}

func (d *cleanerEvaluation) debugSample(sample detectionSample) (evidence, error) {
	mid, _ := strconv.ParseInt(sample.MID, 10, 64)
	a, err := d.loadAccount(mid, sample)
	if err != nil {
		return evidence{}, err
	}
	var aid int64
	if key, ok := videoKey(sample.Video); ok {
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
