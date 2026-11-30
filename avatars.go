package main

import (
	"bytes"
	"context"
	"database/sql"
	"errors"
	"image"
	_ "image/jpeg"
	_ "image/png"
	"io"
	"net/http"
	"net/url"
	"strings"
	"time"
)

func avatarRatio(img image.Image) float64 {
	bounds := img.Bounds()
	var count int
	for y := 0; y < 32; y++ {
		for x := 0; x < 32; x++ {
			r, g, b, a := img.At(bounds.Min.X+(2*x+1)*bounds.Dx()/64, bounds.Min.Y+(2*y+1)*bounds.Dy()/64).RGBA()
			if a == 0 || b < max(r, g) || float64(b)/float64(a) <= 0.18 {
				continue
			}
			span := float64(b - min(r, g))
			if span <= 0.35*float64(b) {
				continue
			}
			hue := 60 * (4 + (float64(r)-float64(g))/span)
			if hue >= 205 && hue <= 250 {
				count++
			}
		}
	}
	return float64(count) / 1024
}

func fetchAvatarRatio(ctx context.Context, client *http.Client, face string) *float64 {
	u, err := url.Parse(face)
	if err != nil || u.User != nil || u.Port() != "" || u.Scheme != "http" && u.Scheme != "https" {
		return nil
	}
	host := u.Hostname()
	if !strings.HasSuffix(host, ".hdslb.com") && !strings.HasSuffix(host, ".biliimg.com") {
		return nil
	}
	u.Scheme = "https"
	u.Path, _, _ = strings.Cut(u.Path, "@")
	u.Path += "@48w_48h.png"
	u.RawPath, u.RawQuery, u.Fragment = "", "", ""
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, u.String(), nil)
	if err != nil {
		return nil
	}
	resp, err := client.Do(req)
	if err != nil {
		return nil
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return nil
	}
	body, err := io.ReadAll(io.LimitReader(resp.Body, 256<<10))
	if err != nil {
		return nil
	}
	config, _, err := image.DecodeConfig(bytes.NewReader(body))
	if err != nil || config.Width <= 0 || config.Height <= 0 || config.Width > 512 || config.Height > 512 {
		return nil
	}
	img, _, err := image.Decode(bytes.NewReader(body))
	if err != nil {
		return nil
	}
	result := avatarRatio(img)
	return &result
}

func (a *app) runAvatarChecks(ctx context.Context) {
	ticker := time.NewTicker(2 * time.Second)
	defer ticker.Stop()
	client := &http.Client{Timeout: 4 * time.Second, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	var cursor int64
	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
		}
		var enabled bool
		if err := a.reader.QueryRowContext(ctx, `SELECT coalesce(json_extract(
 (SELECT config FROM detection_versions ORDER BY id DESC LIMIT 1),'$.avatar'),0)`).Scan(&enabled); err != nil || !enabled {
			continue
		}
		var mid int64
		var face string
		err := a.db.QueryRowContext(ctx, `SELECT u.mid,u.face FROM users u LEFT JOIN detection_avatars d USING(mid)
 WHERE u.mid>? AND u.face<>''
 AND (d.mid IS NULL OR d.face<>u.face OR d.blue IS NULL AND d.checked<?)
 AND EXISTS(SELECT 1 FROM comments c WHERE c.mid=u.mid)
 ORDER BY u.mid LIMIT 1`, cursor, now()-86400).Scan(&mid, &face)
		if errors.Is(err, sql.ErrNoRows) {
			cursor = 0
		}
		if err != nil {
			continue
		}
		cursor = mid
		ratio := fetchAvatarRatio(ctx, client, face)
		if err = a.tx(ctx, func(tx *sql.Tx) error {
			var old *float64
			if err := tx.QueryRow("SELECT blue FROM detection_avatars WHERE mid=?", mid).Scan(&old); err != nil && !errors.Is(err, sql.ErrNoRows) {
				return err
			}
			if _, err := tx.Exec("INSERT OR REPLACE INTO detection_avatars VALUES(?,?,?,?)", mid, face, ratio, now()); err != nil {
				return err
			}
			if (ratio == nil || *ratio < 0.25) && (old == nil || *old < 0.25) {
				return nil
			}
			d, err := newCleanerEvaluation(tx)
			if err != nil || !d.config.Avatar {
				return err
			}
			return d.rescoreAuthor(mid)
		}); err != nil && ctx.Err() == nil {
			a.logError(err)
		}
	}
}
