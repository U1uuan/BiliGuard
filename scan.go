package main

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"net/url"
	"regexp"
	"strconv"
	"strings"
)

type video struct {
	AID       int64  `json:"aid,string"`
	BVID      string `json:"bvid"`
	Title     string `json:"title"`
	MID       int64  `json:"mid,string"`
	Published int64  `json:"published"`
	Expected  int    `json:"expected"`
}
type remoteVideo struct {
	AID    int64  `json:"aid"`
	BVID   string `json:"bvid"`
	Title  string `json:"title"`
	Posted int64  `json:"pubdate"`
	MID    int64  `json:"mid"`
	Author string `json:"author"`
	Owner  struct {
		MID int64 `json:"mid"`
	} `json:"owner"`
	Stat struct {
		Reply int `json:"reply"`
	} `json:"stat"`
}

var bvidPattern = regexp.MustCompile(`^BV[0-9A-Za-z]{10}$`)
var avidPattern = regexp.MustCompile(`(?i)^(av)?([0-9]{1,18})$`)

func videoKey(input string) (url.Values, bool) {
	if strings.Contains(input, "://") {
		u, err := url.Parse(input)
		if err != nil || (u.Hostname() != "www.bilibili.com" && u.Hostname() != "bilibili.com" && u.Hostname() != "m.bilibili.com") {
			return nil, false
		}
		input = strings.TrimSuffix(strings.TrimPrefix(u.Path, "/video/"), "/")
	}
	if bvidPattern.MatchString(input) {
		return url.Values{"bvid": {input}}, true
	}
	if m := avidPattern.FindStringSubmatch(input); m != nil {
		return url.Values{"aid": {m[2]}}, true
	}
	return nil, false
}
func (a *app) search(ctx context.Context, input string) ([]video, error) {
	_, c, err := a.session()
	if err != nil {
		return nil, err
	}
	interval := a.interval(800)
	q, found := videoKey(input)
	var remote []remoteVideo
	if found {
		var v remoteVideo
		if err = a.b.read(ctx, c, interval, "/x/web-interface/view", q, &v); err != nil {
			return nil, err
		}
		remote = []remoteVideo{v}
	} else if input == "" {
		var r struct {
			List []remoteVideo `json:"list"`
		}
		err = a.b.read(ctx, c, interval, "/x/web-interface/popular", url.Values{"pn": {"1"}, "ps": {"20"}}, &r)
		remote = r.List
	} else {
		if strings.Contains(input, "://") {
			return nil, errors.New("请输入 B 站视频的完整链接、BV 号或 AV 号")
		}
		n, e := a.b.identity(ctx, c, interval)
		if e != nil && !signedOut(e) {
			return nil, e
		}
		q = url.Values{"search_type": {"video"}, "keyword": {input}, "page": {"1"}}
		if err = sign(q, n); err != nil {
			return nil, err
		}
		var r struct {
			Result []remoteVideo `json:"result"`
		}
		err = a.b.read(ctx, c, interval, "/x/web-interface/wbi/search/type", q, &r)
		remote = r.Result
	}
	if err != nil {
		return nil, err
	}
	return scanVideos(remote), nil
}

func scanVideos(remote []remoteVideo) []video {
	output := []video{}
	for _, v := range remote {
		if v.AID <= 0 || !bvidPattern.MatchString(v.BVID) {
			continue
		}
		mid := v.Owner.MID
		if mid == 0 {
			mid = v.MID
		}
		title := strings.NewReplacer("<em class=\"keyword\">", "", "</em>", "").Replace(v.Title)
		output = append(output, video{v.AID, v.BVID, title, mid, v.Posted, v.Stat.Reply})
	}
	return output
}

type comment struct {
	ID      int64 `json:"rpid"`
	MID     int64 `json:"mid"`
	Root    int64 `json:"root"`
	Posted  int64 `json:"ctime"`
	Replies int   `json:"rcount"`
	Member  struct {
		Name      string          `json:"uname"`
		Face      string          `json:"avatar"`
		Signature string          `json:"sign"`
		AuthorID  json.RawMessage `json:"mid"`
		Level     struct {
			Current *int `json:"current_level"`
		} `json:"level_info"`
		Official struct {
			Type *int `json:"type"`
		} `json:"official_verify"`
		VIP struct {
			Status *int `json:"vipStatus"`
		} `json:"vip"`
	} `json:"member"`
	Content struct {
		Message string `json:"message"`
	} `json:"content"`
	Inline json.RawMessage `json:"replies"`
}
type replyPage struct {
	Replies    json.RawMessage `json:"replies"`
	TopReplies []comment       `json:"top_replies"`
	Top        struct {
		Upper *comment `json:"upper"`
		Admin *comment `json:"admin"`
		Vote  *comment `json:"vote"`
	} `json:"top"`
	Cursor *struct {
		End        *bool `json:"is_end"`
		Total      int   `json:"all_count"`
		Pagination struct {
			Next string `json:"next_offset"`
		} `json:"pagination_reply"`
	} `json:"cursor"`
	Page *struct {
		Number *int `json:"num"`
		Count  *int `json:"count"`
		Size   *int `json:"size"`
	} `json:"page"`
}

func readReplies(page replyPage) ([]comment, error) {
	var items []comment
	if len(page.Replies) == 0 || json.Unmarshal(page.Replies, &items) != nil {
		return nil, errors.New("评论列表响应缺失或无效")
	}
	for _, c := range items {
		if c.ID <= 0 || c.MID <= 0 || c.Replies < 0 {
			return nil, errors.New("评论记录缺少有效 ID")
		}
	}
	return items, nil
}

func (a *app) scan(ctx context.Context, id, aid int64) error {
	_, c, err := a.session()
	if err != nil {
		return err
	}
	var cursor string
	var done bool
	if err = a.db.QueryRow("SELECT cursor,primary_done FROM scan_tasks WHERE id=?", id).Scan(&cursor, &done); err != nil {
		return err
	}
	if !done {
		identity, err := a.b.identity(ctx, c, a.interval(800))
		if err != nil && !(signedOut(err) && c.Session == "") {
			return err
		}
		for !done {
			q := url.Values{"oid": {num(aid)}, "type": {"1"}, "mode": {"2"}}
			pager, _ := json.Marshal(map[string]string{"offset": cursor})
			q.Set("pagination_str", string(pager))
			if err = sign(q, identity); err != nil {
				return err
			}
			var page replyPage
			if err = a.b.read(ctx, c, a.interval(800), "/x/v2/reply/wbi/main", q, &page); err != nil {
				return err
			}
			if page.Cursor == nil || page.Cursor.End == nil {
				return errors.New("一级评论分页状态无效")
			}
			rows, err := readReplies(page)
			if err != nil {
				return err
			}
			next := page.Cursor.Pagination.Next
			done = *page.Cursor.End
			if !done && (next == "" || next == cursor || len(rows) == 0) {
				return errors.New("一级评论分页没有推进")
			}
			rows = append(rows, page.TopReplies...)
			for _, pinned := range []*comment{page.Top.Upper, page.Top.Admin, page.Top.Vote} {
				if pinned != nil {
					rows = append(rows, *pinned)
				}
			}
			err = a.tx(ctx, func(tx *sql.Tx) error {
				if _, e := tx.Exec("INSERT INTO scan_cursors VALUES(?,?)", id, cursor); e != nil {
					return errors.New("一级评论游标重复，已保留断点")
				}
				authors := make(map[int64]bool)
				var e error
				for _, item := range rows {
					if item.Root != 0 || item.ID <= 0 || item.MID <= 0 || item.Replies < 0 {
						return errors.New("一级评论根记录格式异常")
					}
					added, err := recordComment(tx, aid, 0, item)
					if err != nil {
						return err
					}
					if added {
						authors[item.MID] = true
					}
					var preview []comment
					if len(item.Inline) > 0 && string(item.Inline) != "null" {
						preview, e = readReplies(replyPage{Replies: item.Inline})
						if e != nil {
							return e
						}
					}
					for _, reply := range preview {
						if reply.Root != item.ID {
							return errors.New("内嵌回复所属楼层异常")
						}
						added, err := recordComment(tx, aid, item.ID, reply)
						if err != nil {
							return err
						}
						if added {
							authors[reply.MID] = true
						}
					}
					if item.Replies > 0 || len(preview) > 0 {
						if _, e = tx.Exec("INSERT INTO scan_threads(task,root,expected) VALUES(?,?,?) ON CONFLICT(task,root) DO UPDATE SET expected=max(expected,excluded.expected)", id, item.ID, item.Replies); e != nil {
							return e
						}
					}
				}
				if e = rescoreScanPage(tx, aid, authors); e != nil {
					return e
				}
				if _, e = tx.Exec("UPDATE scan_tasks SET cursor=?,primary_done=?,expected=max(expected,?),updated=? WHERE id=?", next, done, page.Cursor.Total, now(), id); e != nil {
					return e
				}
				return audit(tx, "保存一级评论断点", fmt.Sprintf("任务 %d，本页 %d 条", id, len(rows)))
			})
			if err != nil {
				return err
			}
			cursor = next
		}
	}
	for {
		var root int64
		var pn int
		err = a.db.QueryRow("SELECT root,next_page FROM scan_threads WHERE task=? AND done=0 ORDER BY root LIMIT 1", id).Scan(&root, &pn)
		if errors.Is(err, sql.ErrNoRows) {
			return nil
		}
		if err != nil {
			return err
		}
		var page replyPage
		q := url.Values{"oid": {num(aid)}, "type": {"1"}, "root": {num(root)}, "pn": {strconv.Itoa(pn)}, "ps": {"20"}}
		if err = a.b.read(ctx, c, a.interval(800), "/x/v2/reply/reply", q, &page); err != nil {
			return err
		}
		rows, err := readReplies(page)
		if err != nil {
			return err
		}
		p := page.Page
		if p == nil || p.Number == nil || *p.Number != pn || p.Count == nil || *p.Count < 0 || p.Size == nil || *p.Size < 1 || *p.Size > 50 || len(rows) > *p.Size {
			return errors.New("二级评论分页元数据异常")
		}
		complete := pn*(*p.Size) >= *p.Count
		err = a.tx(ctx, func(tx *sql.Tx) error {
			authors := make(map[int64]bool)
			var e error
			for _, item := range rows {
				if item.Root != root {
					return errors.New("二级评论所属楼层异常")
				}
				added, err := recordComment(tx, aid, root, item)
				if err != nil {
					return err
				}
				if added {
					authors[item.MID] = true
				}
			}
			if e = rescoreScanPage(tx, aid, authors); e != nil {
				return e
			}
			missing := 0
			if complete {
				var count int
				if e = tx.QueryRow("SELECT count(*) FROM comments WHERE aid=? AND root=?", aid, root).Scan(&count); e != nil {
					return e
				}
				missing = max(0, *p.Count-count)
			}
			if _, e = tx.Exec("UPDATE scan_threads SET next_page=?,done=?,expected=?,missing=? WHERE task=? AND root=?", pn+1, complete, *p.Count, missing, id, root); e != nil {
				return e
			}
			return audit(tx, "保存二级评论断点", fmt.Sprintf("任务 %d，楼层 %d，第 %d 页", id, root, pn))
		})
		if err != nil {
			return err
		}
	}
}
func (a *app) queue(ctx context.Context, videos []video) error {
	a.tasks.Lock()
	defer a.tasks.Unlock()
	return a.tx(ctx, func(tx *sql.Tx) error {
		_, err := queueVideos(tx, videos, "manual")
		return err
	})
}

func queueVideos(tx *sql.Tx, videos []video, origin string) (int64, error) {
	var added int64
	for _, v := range videos {
		if v.AID <= 0 || !bvidPattern.MatchString(v.BVID) || len(v.Title) > 1000 || v.Expected < 0 {
			return 0, errors.New("待扫描视频参数无效")
		}
		if _, e := tx.Exec("INSERT INTO videos VALUES(?,?,?,?,?,?) ON CONFLICT(aid) DO UPDATE SET bvid=excluded.bvid,title=excluded.title,mid=excluded.mid,published=excluded.published,expected=excluded.expected", v.AID, v.BVID, v.Title, v.MID, v.Published, v.Expected); e != nil {
			return 0, e
		}
		result, e := tx.Exec(`INSERT INTO scan_tasks(aid,status,updated,origin) VALUES(?,'queued',?,?)
			ON CONFLICT(aid) DO UPDATE SET status='queued',error='',updated=excluded.updated,origin=excluded.origin
			WHERE scan_tasks.status='removed' AND excluded.origin='manual'`, v.AID, now(), origin)
		if e != nil {
			return 0, e
		}
		n, e := result.RowsAffected()
		if e != nil {
			return 0, e
		}
		if n > 0 {
			if e = audit(tx, "加入扫描队列", v.BVID+" "+origin); e != nil {
				return 0, e
			}
			added += n
		}
	}
	return added, nil
}
func (a *app) taskState(ctx context.Context, id int64, pause bool) error {
	op := "resume"
	if pause {
		op = "pause"
	}
	return a.updateScanTask(ctx, id, op)
}

func (a *app) updateScanTask(ctx context.Context, id int64, op string) error {
	a.tasks.Lock()
	defer a.tasks.Unlock()
	status, allowed := "queued", "('paused','failed')"
	switch op {
	case "pause":
		status, allowed = "paused", "('queued','running')"
	case "remove":
		status, allowed = "removed", "('queued','running','paused','failed','done')"
	case "resume":
	default:
		return errors.New("任务操作无效")
	}
	if err := a.tx(ctx, func(tx *sql.Tx) error {
		r, e := tx.Exec("UPDATE scan_tasks SET status=?,updated=?,error='',origin=CASE WHEN ?='queued' AND coalesce((SELECT value FROM settings WHERE key='rank_scan'),'0')='0' THEN 'manual' ELSE origin END WHERE id=? AND status IN "+allowed, status, now(), status, id)
		if e != nil {
			return e
		}
		n, e := r.RowsAffected()
		if e != nil {
			return e
		}
		if n != 1 {
			return errors.New("当前任务状态无法执行该操作")
		}
		return audit(tx, "更新扫描任务", num(id)+" "+status)
	}); err != nil {
		return err
	}
	if cancel := a.active[id]; op != "resume" && cancel != nil {
		cancel()
	}
	return nil
}
func (a *app) dispatch(ctx context.Context) {
	a.tasks.Lock()
	defer a.tasks.Unlock()
	limit := a.integer("workers", 2)
	for len(a.active) < limit {
		var id, aid int64
		if a.db.QueryRow(`SELECT id,aid FROM scan_tasks WHERE status='queued' AND
			(origin='manual' OR (SELECT value FROM settings WHERE key='rank_scan')='1')
			ORDER BY id LIMIT 1`).Scan(&id, &aid) != nil {
			return
		}
		if a.active[id] != nil {
			return
		}
		if e := a.tx(ctx, func(tx *sql.Tx) error {
			if _, e := tx.Exec("UPDATE scan_tasks SET status='running',updated=? WHERE id=?", now(), id); e != nil {
				return e
			}
			return audit(tx, "扫描开始", num(id))
		}); e != nil {
			return
		}
		taskCtx, cancel := context.WithCancel(ctx)
		a.active[id] = cancel
		a.jobs.Add(1)
		go func() {
			defer a.jobs.Done()
			defer cancel()
			err := a.scan(taskCtx, id, aid)
			a.tasks.Lock()
			defer a.tasks.Unlock()
			delete(a.active, id)
			status, detail := "done", ""
			if err != nil {
				status, detail = "failed", err.Error()
			}
			if risk(err) {
				status = "paused"
				for _, cancel := range a.active {
					cancel()
				}
				if e := a.tx(context.Background(), func(tx *sql.Tx) error {
					if _, e := tx.Exec("UPDATE scan_tasks SET status='paused',error=?,updated=? WHERE status IN ('queued','running') AND id<>?", detail, now(), id); e != nil {
						return e
					}
					if e := stopRanking(tx, detail); e != nil {
						return e
					}
					return audit(tx, "平台限制请求，暂停扫描队列", detail)
				}); e != nil {
					a.logError(e)
				}
			}
			if ctx.Err() != nil {
				return
			}
			if e := a.tx(ctx, func(tx *sql.Tx) error {
				r, e := tx.Exec("UPDATE scan_tasks SET status=?,error=?,updated=? WHERE id=? AND status='running'", status, detail, now(), id)
				if e != nil {
					return e
				}
				count, e := r.RowsAffected()
				if e != nil || count == 0 {
					return e
				}
				return audit(tx, "扫描结算", num(id)+" "+status+" "+detail)
			}); e != nil {
				a.logError(e)
			}
		}()
	}
}

const scanRowsQuery = `SELECT t.id,CAST(t.aid AS TEXT) aid,v.bvid,v.title,t.status,t.error,t.updated,t.primary_done,t.origin,
 (SELECT count(*) FROM comments c WHERE c.aid=t.aid AND root=0) AS primary_count,
 (SELECT count(*) FROM comments c WHERE c.aid=t.aid AND root<>0) AS secondary_count,
 (SELECT count(*) FROM scan_threads s WHERE s.task=t.id AND done=1) AS threads_done,
 (SELECT count(*) FROM scan_threads s WHERE s.task=t.id) AS threads,
 (SELECT coalesce(sum(missing),0) FROM scan_threads s WHERE s.task=t.id AND s.done=1) AS missing_replies,
 max(t.expected,v.expected) AS expected FROM scan_tasks t JOIN videos v USING(aid)`

func (a *app) scanRows() ([]map[string]any, error) {
	return a.query(scanRowsQuery + ` WHERE t.status IN ('queued','running','paused','failed') ORDER BY t.id DESC LIMIT 200`)
}
