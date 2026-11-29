package main

import (
	"encoding/json"
	"os"
	"testing"
)

type paritySample struct {
	detectionSample
	ID      string `json:"id"`
	Context struct {
		TopCount   *int `json:"top_count"`
		PriorPages int  `json:"prior_pages"`
		CalledOut  int  `json:"called_out"`
	} `json:"context"`
}
type parityRow struct {
	Sample paritySample `json:"sample"`
	Score  int          `json:"score"`
	Raw    int          `json:"raw"`
	Level  string       `json:"level"`
}

func parityCorpus(t testing.TB) []parityRow {
	t.Helper()
	file, err := os.ReadFile("tests/fixtures/upstream_parity.json")
	if err != nil {
		t.Fatal(err)
	}
	var rows []parityRow
	if err = json.Unmarshal(file, &rows); err != nil {
		t.Fatal(err)
	}
	return rows
}
func rawCleaner(s paritySample) sourceScore {
	var history []detectionSample
	top := 0
	if !s.IsReply {
		top++
	}
	for _, h := range s.History {
		if s.Video != "" && h.Video == s.Video {
			history = append(history, detectionSample{Text: h.Text, Nickname: s.Nickname, IsReply: h.IsReply})
			if !h.IsReply {
				top++
			}
		}
	}
	if s.Context.TopCount != nil {
		top = *s.Context.TopCount
	}
	return judgeCleaner(s.detectionSample, history, cleanerContext{topCount: top, priorPages: s.Context.PriorPages, calledOut: s.Context.CalledOut, isUP: s.IsUP})
}
func TestUpstreamGoMatchesPinnedJavaScript(t *testing.T) {
	rows := parityCorpus(t)
	for _, row := range rows {
		s := row.Sample
		result := rawCleaner(s)
		if result.Score != row.Score || result.Raw != row.Raw {
			t.Errorf("%s Cleaner Go=%d/%d JS=%d/%d", s.ID, result.Score, result.Raw, row.Score, row.Raw)
		}
		want := map[string]string{"fish": likely, "suspect": uncertain, "human": "NO_EVIDENCE"}[row.Level]
		if got := cleanerClass(result.Score); got != want {
			t.Errorf("%s: Go=%s JS=%s", s.ID, got, row.Level)
		}
	}
	t.Logf("Cleaner score and raw score matched for %d inputs", len(rows))
}
func TestCleanerDecisionThreshold(t *testing.T) {
	for score, want := range map[int]string{0: "NO_EVIDENCE", 34: "NO_EVIDENCE", 35: uncertain, 59: uncertain, 60: likely, 99: likely} {
		if got := cleanerClass(score); got != want {
			t.Errorf("score %d: got %s, want %s", score, got, want)
		}
	}
}

var classifierSink int

func BenchmarkCleanerOffline(b *testing.B) {
	rows := parityCorpus(b)
	b.ReportAllocs()
	i := 0
	for b.Loop() {
		classifierSink = rawCleaner(rows[i%len(rows)].Sample).Score
		i++
	}
}
