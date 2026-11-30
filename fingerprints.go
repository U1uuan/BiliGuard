package main

import (
	"database/sql"
	"hash/fnv"
	"math/bits"
	"strings"
	"unicode"
)

type commentFingerprint struct {
	id, aid, exact, normalized, similarity int64
}

func fingerprintHash(text string) uint64 {
	h := fnv.New64a()
	_, _ = h.Write([]byte(text))
	return h.Sum64()
}

func makeFingerprint(body string) commentFingerprint {
	var out commentFingerprint
	normalized := strings.Map(func(r rune) rune {
		if unicode.IsLetter(r) || unicode.IsNumber(r) {
			return unicode.ToLower(r)
		}
		return -1
	}, cleanerInvisible.Replace(body))
	runes := []rune(normalized)
	if len(runes) < 24 || len(runes) > 4096 {
		return out
	}
	out.exact = int64(fingerprintHash(body))
	out.normalized = int64(fingerprintHash(normalized))
	var votes [64]int
	unique := make(map[string]bool)
	for i := 0; i+3 <= len(runes); i++ {
		token := string(runes[i : i+3])
		if unique[token] {
			continue
		}
		unique[token] = true
		h := fingerprintHash(token)
		for j := range votes {
			if h&(uint64(1)<<j) != 0 {
				votes[j]++
			} else {
				votes[j]--
			}
		}
	}
	if len(unique) < 12 {
		return commentFingerprint{}
	}
	for j, v := range votes {
		if v > 0 {
			out.similarity |= int64(uint64(1) << j)
		}
	}
	return out
}

func loadFingerprints(tx *sql.Tx, mid int64) ([]commentFingerprint, error) {
	rows, err := tx.Query(`SELECT c.rpid,c.aid,f.exact,f.normalized,f.simhash,CASE WHEN f.rpid IS NULL THEN c.body ELSE '' END
 FROM comments c LEFT JOIN detection_fingerprints f USING(rpid) WHERE c.mid=? ORDER BY c.posted DESC,c.rpid DESC LIMIT 192`, mid)
	if err != nil {
		return nil, err
	}
	var data, missing []commentFingerprint
	for rows.Next() {
		var fp commentFingerprint
		var exact, normalized, similarity sql.NullInt64
		var body string
		if err = rows.Scan(&fp.id, &fp.aid, &exact, &normalized, &similarity, &body); err != nil {
			rows.Close()
			return nil, err
		}
		if exact.Valid {
			fp.exact, fp.normalized, fp.similarity = exact.Int64, normalized.Int64, similarity.Int64
		} else {
			made := makeFingerprint(body)
			fp.exact, fp.normalized, fp.similarity = made.exact, made.normalized, made.similarity
			missing = append(missing, fp)
		}
		if fp.normalized != 0 {
			data = append(data, fp)
		}
	}
	err = rows.Err()
	rows.Close()
	if err != nil {
		return nil, err
	}
	for _, fp := range missing {
		if _, err = tx.Exec("INSERT OR IGNORE INTO detection_fingerprints VALUES(?,?,?,?)", fp.id, fp.exact, fp.normalized, fp.similarity); err != nil {
			return nil, err
		}
	}
	return data, nil
}

func repeatedFingerprints(items []commentFingerprint) map[int64]bool {
	result := make(map[int64]bool)
	for i, a := range items {
		for _, b := range items[:i] {
			if a.aid != b.aid && (a.normalized == b.normalized || bits.OnesCount64(uint64(a.similarity^b.similarity)) <= 4) {
				result[a.aid], result[b.aid] = true, true
			}
		}
	}
	return result
}
