package main

import (
	"context"
	"crypto/md5"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"path"
	"strconv"
	"strings"
	"time"
)

type apiError struct{ code int }

var errRelationCheckOld = errors.New("实时关系核验已过期，请重新确认")

func (e apiError) Error() string { return fmt.Sprintf("B 站接口返回代码 %d", e.code) }
func risk(err error) bool {
	var e apiError
	return errors.As(err, &e) && (e.code == 412 || e.code == 429 || e.code == 403 || e.code == -412 || e.code == -352 || e.code == -509 || e.code == -799 || e.code == -401)
}
func signedOut(err error) bool { var e apiError; return errors.As(err, &e) && e.code == -101 }
func blacklistFull(err error) bool {
	var e apiError
	return errors.As(err, &e) && e.code == 22008
}

type credential struct {
	Session        string
	CSRF           string
	UID            string
	RefreshToken   string `json:",omitempty"`
	PendingConfirm string `json:",omitempty"`
}
type profile struct {
	MID   int64  `json:"mid"`
	Name  string `json:"uname"`
	Face  string `json:"face"`
	Since int64  `json:"mtime"`
}
type nav struct {
	Logged bool   `json:"isLogin"`
	MID    int64  `json:"mid"`
	Name   string `json:"uname"`
	Face   string `json:"face"`
	WBI    struct {
		Image string `json:"img_url"`
		Sub   string `json:"sub_url"`
	} `json:"wbi_img"`
}
type bili struct {
	api, passport string
	web           string
	http          *http.Client
	gate          chan struct{}
	next          time.Time
}

func newBili() *bili {
	return &bili{api: "https://api.bilibili.com", passport: "https://passport.bilibili.com", web: "https://www.bilibili.com", http: &http.Client{
		Timeout: 15 * time.Second, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
	}, gate: make(chan struct{}, 1)}
}
func (b *bili) request(ctx context.Context, c credential, interval time.Duration, domain, endpoint string, query, form url.Values, result any) ([]*http.Cookie, error) {
	return b.requestBefore(ctx, c, interval, domain, endpoint, query, form, result, time.Time{})
}

type biliReservationKey struct{}

func (b *bili) reserve(ctx context.Context) (context.Context, func(), error) {
	select {
	case b.gate <- struct{}{}:
		return context.WithValue(ctx, biliReservationKey{}, b), func() { <-b.gate }, nil
	case <-ctx.Done():
		return ctx, nil, ctx.Err()
	}
}

func (b *bili) requestBefore(ctx context.Context, c credential, interval time.Duration, domain, endpoint string, query, form url.Values, result any, deadline time.Time) ([]*http.Cookie, error) {
	if ctx.Value(biliReservationKey{}) != b {
		_, release, err := b.reserve(ctx)
		if err != nil {
			return nil, err
		}
		defer release()
	}
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	if err := b.waitSlot(ctx, interval, deadline); err != nil {
		return nil, err
	}
	method := http.MethodGet
	var body io.Reader
	if form != nil {
		method = http.MethodPost
		body = strings.NewReader(form.Encode())
	}
	req, err := http.NewRequestWithContext(ctx, method, domain+endpoint+"?"+query.Encode(), body)
	if err != nil {
		return nil, errors.New("创建 B 站请求失败")
	}
	biliHeaders(req, c)
	if form != nil {
		req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
		req.Header.Set("Origin", "https://www.bilibili.com")
	}
	resp, err := b.http.Do(req)
	if err != nil {
		return nil, errors.New("B 站网络请求失败或超时")
	}
	defer resp.Body.Close()
	if resp.StatusCode != 200 {
		e := apiError{resp.StatusCode}
		if risk(e) || resp.StatusCode == 503 {
			b.next = time.Now().Add(30 * time.Second)
		}
		return nil, e
	}
	var envelope struct {
		Code *int            `json:"code"`
		Data json.RawMessage `json:"data"`
	}
	if json.NewDecoder(io.LimitReader(resp.Body, 16<<20)).Decode(&envelope) != nil || envelope.Code == nil {
		return nil, errors.New("B 站响应格式异常")
	}
	var decodeErr error
	if result != nil && len(envelope.Data) > 0 && string(envelope.Data) != "null" {
		decodeErr = json.Unmarshal(envelope.Data, result)
	}
	if *envelope.Code != 0 {
		e := apiError{*envelope.Code}
		if risk(e) {
			b.next = time.Now().Add(30 * time.Second)
		}
		return nil, e
	}
	if decodeErr != nil || result != nil && (len(envelope.Data) == 0 || string(envelope.Data) == "null") {
		return nil, errors.New("B 站数据格式异常")
	}
	return resp.Cookies(), nil
}

func (b *bili) waitSlot(ctx context.Context, interval time.Duration, deadline time.Time) error {
	if !deadline.IsZero() && b.next.After(deadline) {
		return errRelationCheckOld
	}
	if delay := time.Until(b.next); delay > 0 {
		timer := time.NewTimer(delay)
		defer timer.Stop()
		select {
		case <-timer.C:
		case <-ctx.Done():
			return ctx.Err()
		}
	}
	if !deadline.IsZero() && time.Now().After(deadline) {
		return errRelationCheckOld
	}
	b.next = time.Now().Add(interval)
	return nil
}

func biliHeaders(req *http.Request, c credential) {
	req.Header.Set("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36")
	req.Header.Set("Referer", "https://www.bilibili.com/")
	req.Header.Set("Accept", "application/json")
	if c.Session != "" {
		req.AddCookie(&http.Cookie{Name: "SESSDATA", Value: c.Session})
		req.AddCookie(&http.Cookie{Name: "bili_jct", Value: c.CSRF})
		req.AddCookie(&http.Cookie{Name: "DedeUserID", Value: c.UID})
	}
}
func (b *bili) read(ctx context.Context, c credential, d time.Duration, endpoint string, q url.Values, out any) error {
	_, err := b.request(ctx, c, d, b.api, endpoint, q, nil, out)
	return err
}
func (b *bili) identity(ctx context.Context, c credential, d time.Duration) (nav, error) {
	var n nav
	err := b.read(ctx, c, d, "/x/web-interface/nav", nil, &n)
	return n, err
}
func num(n int64) string { return strconv.FormatInt(n, 10) }
func (b *bili) followCount(ctx context.Context, c credential, d time.Duration, owner int64) (int, error) {
	var r struct {
		Following *int `json:"following"`
	}
	err := b.read(ctx, c, d, "/x/relation/stat", url.Values{"vmid": {num(owner)}}, &r)
	if err != nil {
		return 0, err
	}
	if r.Following == nil || *r.Following < 0 || *r.Following > 100000 {
		return 0, errors.New("关注总数无效")
	}
	return *r.Following, nil
}
func (b *bili) snapshot(ctx context.Context, c credential, d time.Duration, owner int64, follow bool) ([]profile, int, error) {
	endpoint := "/x/relation/blacks"
	expected := -1
	if follow {
		endpoint = "/x/relation/followings"
		var err error
		expected, err = b.followCount(ctx, c, d, owner)
		if err != nil {
			return nil, 0, err
		}
	}
	const size = 50
	seen := map[int64]bool{}
	entries := []profile{}
	for page := 1; page <= 2000; page++ {
		q := url.Values{"pn": {strconv.Itoa(page)}, "ps": {"50"}}
		if follow {
			q.Set("vmid", num(owner))
		}
		var r struct {
			Total *int            `json:"total"`
			List  json.RawMessage `json:"list"`
		}
		if err := b.read(ctx, c, d, endpoint, q, &r); err != nil {
			return nil, max(expected, 0), err
		}
		if r.Total == nil || *r.Total < 0 || *r.Total > 100000 || len(r.List) == 0 {
			return nil, max(expected, 0), errors.New("列表页缺少总数或列表")
		}
		if expected < 0 {
			expected = *r.Total
		}
		if *r.Total != expected {
			return nil, expected, errors.New("分页期间列表总数不一致")
		}
		var list []profile
		if json.Unmarshal(r.List, &list) != nil || len(list) != min(size, expected-len(entries)) {
			return nil, expected, errors.New("分页条数不完整")
		}
		for _, p := range list {
			if p.MID <= 0 || p.MID == owner || seen[p.MID] {
				return nil, expected, errors.New("分页包含非法或重复的 MID")
			}
			seen[p.MID] = true
			entries = append(entries, p)
		}
		if len(entries) == expected {
			if follow {
				count, err := b.followCount(ctx, c, d, owner)
				if err != nil {
					return nil, expected, err
				}
				if count != expected {
					return nil, expected, errors.New("关注总数在分页期间发生变化")
				}
			}
			return entries, expected, nil
		}
	}
	return nil, max(expected, 0), errors.New("列表超过分页上限")
}
func (b *bili) relation(ctx context.Context, c credential, d time.Duration, mid int64) (int, error) {
	var r struct {
		MID       *int64 `json:"mid"`
		Attribute *int   `json:"attribute"`
		MTime     *int64 `json:"mtime"`
	}
	err := b.read(ctx, c, d, "/x/relation", url.Values{"fid": {num(mid)}}, &r)
	if err != nil {
		return -1, err
	}
	if r.MID == nil || r.Attribute == nil {
		return -1, errors.New("关系响应缺少对应账号或状态")
	}
	if *r.MID == mid {
		return *r.Attribute, nil
	}
	// Bilibili returns this empty relation for an unfollowed target.
	if *r.MID == 0 && *r.Attribute == 0 && r.MTime != nil && *r.MTime == 0 && c.Session != "" {
		return 0, nil
	}
	return -1, errors.New("关系响应的账号与请求目标不一致")
}
func (b *bili) modify(ctx context.Context, c credential, d time.Duration, mid int64, act string, deadline time.Time) error {
	if c.Session == "" || c.CSRF == "" {
		return errors.New("登录凭据不完整")
	}
	_, err := b.requestBefore(ctx, c, d, b.api, "/x/relation/modify", nil, url.Values{"fid": {num(mid)}, "act": {act}, "re_src": {"11"}, "csrf": {c.CSRF}}, nil, deadline)
	return err
}

var mixOrder = []int{46, 47, 18, 2, 53, 8, 23, 32, 15, 50, 10, 31, 58, 3, 45, 35, 27, 43, 5, 49, 33, 9, 42, 19, 29, 28, 14, 39, 12, 38, 41, 13}

func sign(q url.Values, n nav) error {
	image := strings.TrimSuffix(path.Base(n.WBI.Image), ".png")
	sub := strings.TrimSuffix(path.Base(n.WBI.Sub), ".png")
	if len(image) != 32 || len(sub) != 32 {
		return errors.New("B 站 WBI 签名参数不可用")
	}
	source := image + sub
	var mix []byte
	for _, i := range mixOrder {
		mix = append(mix, source[i])
	}
	q.Set("wts", num(time.Now().Unix()))
	for k, v := range q {
		for i, s := range v {
			v[i] = strings.Map(func(r rune) rune {
				if strings.ContainsRune("!'()*", r) {
					return -1
				}
				return r
			}, s)
		}
		q[k] = v
	}
	encoded := strings.ReplaceAll(q.Encode(), "+", "%20")
	q.Set("w_rid", fmt.Sprintf("%x", md5.Sum([]byte(encoded+string(mix)))))
	return nil
}
