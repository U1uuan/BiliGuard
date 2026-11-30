package main

import (
	"database/sql"
	"embed"
	"slices"
	"strings"
)

const (
	cleanerSource    = "https://github.com/liyupi/dafeiyu-cleaner/blob/32866038316f81d77557f20a213b8c3723bf9ce0/dafeiyu-cleaner/src/detector.js"
	cleanerRevision  = "32866038316f81d77557f20a213b8c3723bf9ce0"
	cleanerThreshold = 60
	cleanerMode      = "cleaner"
)

//go:embed third_party/dafeiyu-cleaner-LICENSE.txt
var detectionLicenses embed.FS

type detectionHistory struct {
	Video   string `json:"video"`
	Text    string `json:"text"`
	Posted  int64  `json:"posted,omitempty"`
	IsReply bool   `json:"is_reply,omitempty"`
}

type detectionSample struct {
	Text       string             `json:"text"`
	Nickname   string             `json:"nickname,omitempty"`
	Signature  string             `json:"signature,omitempty"`
	MID        string             `json:"mid,omitempty"`
	CommentID  string             `json:"comment_id,omitempty"`
	Video      string             `json:"video,omitempty"`
	Posted     int64              `json:"posted,omitempty"`
	History    []detectionHistory `json:"history,omitempty"`
	Level      *int               `json:"level,omitempty"`
	Verify     *int               `json:"verify,omitempty"`
	VIP        *int               `json:"vip,omitempty"`
	AvatarBlue *float64           `json:"avatar_blue,omitempty"`
	IsReply    bool               `json:"is_reply,omitempty"`
	IsUP       bool               `json:"is_up,omitempty"`
}

type evidence struct {
	Class      string      `json:"class"`
	Rules      []string    `json:"rules"`
	Keywords   []string    `json:"keywords"`
	Normalized string      `json:"normalized"`
	Reason     string      `json:"reason"`
	Version    int64       `json:"version"`
	Mode       string      `json:"mode"`
	Offline    sourceScore `json:"offline"`
}

type engineRule struct {
	ID      string `json:"id"`
	Label   string `json:"label"`
	Pattern string `json:"pattern"`
	Weight  int    `json:"weight"`
}

func engineCatalog() []engineRule {
	var entries []engineRule
	for _, table := range [][]weightedPattern{cleanerNAME, cleanerSIGN, cleanerTEXT, cleanerHUMAN} {
		for _, p := range table {
			entries = append(entries, engineRule{p.id, p.label, p.pattern, p.weight})
		}
	}
	return append(entries, extraCleanerRules()...)
}

func detectionVersion(q interface{ QueryRow(string, ...any) *sql.Row }) (int64, error) {
	var version int64
	err := q.QueryRow("SELECT max(id) FROM detection_versions").Scan(&version)
	return version, err
}

func cleanerClass(score int) string {
	return cleanerClassAt(score, cleanerThreshold)
}

func cleanerClassAt(score, threshold int) string {
	switch {
	case score >= threshold:
		return likely
	case score >= max(25, threshold-25):
		return uncertain
	default:
		return "NO_EVIDENCE"
	}
}

func cleanerEvidence(version int64, text string, score sourceScore) evidence {
	if score.Signals == nil {
		score.Signals = []scoreDetail{}
	}
	threshold := score.threshold
	if threshold == 0 {
		threshold = cleanerThreshold
	}
	e := evidence{Class: cleanerClassAt(score.Score, threshold), Normalized: cleanerInvisible.Replace(text),
		Rules: []string{}, Keywords: []string{}, Version: version, Mode: cleanerMode, Offline: score}
	slices.SortStableFunc(e.Offline.Signals, func(a, b scoreDetail) int { return b.Weight - a.Weight })
	for _, sig := range e.Offline.Signals {
		if sig.Weight == 0 {
			continue
		}
		e.Rules = append(e.Rules, sig.Label)
		if sig.Hit != "" && !slices.Contains(e.Keywords, sig.Hit) {
			e.Keywords = append(e.Keywords, sig.Hit)
		}
	}
	switch e.Class {
	case likely:
		e.Reason = "Cleaner 判定为大肥鱼"
	case uncertain:
		e.Reason = "Cleaner 判定为可疑"
	default:
		e.Reason = "Cleaner 未达到可疑阈值"
	}
	if len(e.Rules) != 0 {
		e.Reason += " · " + strings.Join(e.Rules, "、")
	}
	return e
}
