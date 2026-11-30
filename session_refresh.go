package main

import (
	"context"
	"crypto/rand"
	"crypto/rsa"
	"crypto/sha256"
	"crypto/x509"
	"encoding/base64"
	"encoding/hex"
	"errors"
	"io"
	"net/http"
	"net/url"
	"regexp"
	"time"
)

const refreshPublicKey = "MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQDLgd2OAkcGVtoE3ThUREbio0EgUc/prcajMKXvkCKFCWhJYJcLkcM2DKKcSeFpD/j6Boy538YXnR6VhcuUJOhH2x71nzPjfdTcqMz7djHum0qSZA0AyCBDABUqCrfNgCiJ00Ra7GmRj+YCK1NJEuewlb40JNrRuoEUXpabUzGB8QIDAQAB"

var refreshTicket = regexp.MustCompile(`(?i)<div\b[^>]*\bid\s*=\s*["']1-name["'][^>]*>\s*([0-9a-z_-]{16,256})\s*</div>`)

func credentialFromCookies(cookies []*http.Cookie) credential {
	var result credential
	for _, c := range cookies {
		switch c.Name {
		case "SESSDATA":
			result.Session = c.Value
		case "bili_jct":
			result.CSRF = c.Value
		case "DedeUserID":
			result.UID = c.Value
		}
	}
	return result
}

func (b *bili) cookieTicket(ctx context.Context, c credential, interval time.Duration, timestamp int64) (string, error) {
	key, err := base64.StdEncoding.DecodeString(refreshPublicKey)
	if err != nil {
		return "", err
	}
	public, err := x509.ParsePKIXPublicKey(key)
	if err != nil {
		return "", err
	}
	pub, ok := public.(*rsa.PublicKey)
	if !ok {
		return "", errors.New("B 站续期公钥无效")
	}
	code, err := rsa.EncryptOAEP(sha256.New(), rand.Reader, pub, []byte("refresh_"+num(timestamp)), nil)
	if err != nil {
		return "", err
	}
	_, release, err := b.reserve(ctx)
	if err != nil {
		return "", err
	}
	defer release()
	if err = b.waitSlot(ctx, interval, time.Time{}); err != nil {
		return "", err
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, b.web+"/correspond/1/"+hex.EncodeToString(code), nil)
	if err != nil {
		return "", errors.New("无法建立 B 站续期请求")
	}
	biliHeaders(req, c)
	req.Header.Set("Accept", "text/html")
	resp, err := b.http.Do(req)
	if err != nil {
		return "", errors.New("无法获取 B 站续期校验页")
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		err = apiError{resp.StatusCode}
		if risk(err) {
			b.next = time.Now().Add(30 * time.Second)
		}
		return "", err
	}
	body, err := io.ReadAll(io.LimitReader(resp.Body, 256<<10))
	if err != nil {
		return "", errors.New("读取 B 站续期校验页失败")
	}
	match := refreshTicket.FindSubmatch(body)
	if len(match) != 2 {
		return "", errors.New("B 站续期校验页缺少口令")
	}
	return string(match[1]), nil
}

func (a *app) refreshSession(ctx context.Context) error {
	a.accounts.Lock()
	defer a.accounts.Unlock()
	n, c, err := a.session()
	if err != nil || !n.Logged || c.RefreshToken == "" || a.expired.Load() {
		return err
	}
	d := a.interval(800)
	if c.PendingConfirm == "" {
		var info struct {
			Refresh   *bool `json:"refresh"`
			Timestamp int64 `json:"timestamp"`
		}
		_, err = a.b.request(ctx, c, d, a.b.passport, "/x/passport-login/web/cookie/info", nil, nil, &info)
		if err != nil {
			return err
		}
		if info.Refresh == nil {
			return errors.New("B 站续期状态缺失")
		}
		if !*info.Refresh {
			return nil
		}
		if info.Timestamp <= 0 {
			return errors.New("B 站续期时间缺失")
		}
		csrf, err := a.b.cookieTicket(ctx, c, d, info.Timestamp)
		if err != nil {
			return err
		}
		var updated struct {
			Status       *int   `json:"status"`
			RefreshToken string `json:"refresh_token"`
		}
		cookies, err := a.b.request(ctx, c, d, a.b.passport, "/x/passport-login/web/cookie/refresh", nil,
			url.Values{"csrf": {c.CSRF}, "refresh_csrf": {csrf}, "source": {"main_web"}, "refresh_token": {c.RefreshToken}}, &updated)
		if err != nil {
			return err
		}
		next := credentialFromCookies(cookies)
		if updated.Status == nil || *updated.Status != 0 || updated.RefreshToken == "" || next.Session == "" || next.CSRF == "" || next.UID != num(n.MID) {
			return errors.New("B 站续期返回的会话缺失或账号不匹配")
		}
		identity, err := a.b.identity(ctx, next, d)
		if err != nil {
			return err
		}
		if !identity.Logged || identity.MID != n.MID {
			return errors.New("续期后的 B 站账号校验失败")
		}
		next.RefreshToken, next.PendingConfirm = updated.RefreshToken, c.RefreshToken
		if err = a.writeSession(ctx, identity, next, "保存续期会话", false); err != nil {
			return err
		}
		a.authEpoch.Add(1)
		c, n = next, identity
	}
	_, err = a.b.request(ctx, c, d, a.b.passport, "/x/passport-login/web/confirm/refresh", nil,
		url.Values{"csrf": {c.CSRF}, "refresh_token": {c.PendingConfirm}}, nil)
	if err != nil {
		return err
	}
	c.PendingConfirm = ""
	return a.writeSession(ctx, n, c, "确认会话续期", false)
}

func (a *app) runSessionRefresh(ctx context.Context) {
	timer := time.NewTimer(time.Minute)
	defer timer.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-timer.C:
		}
		delay := time.Hour
		if err := a.refreshSession(ctx); err != nil && ctx.Err() == nil {
			message := "登录续期失败：" + err.Error()
			a.cookieError.Store(&message)
			a.autoArmed.Store(false)
			if signedOut(err) {
				a.expired.Store(true)
				a.setFollowError("登录已失效，请重新扫码")
			}
			a.logError(errors.New(message))
			delay = 15 * time.Minute
		} else if err == nil {
			a.cookieError.Store(nil)
		}
		timer.Reset(delay)
	}
}
