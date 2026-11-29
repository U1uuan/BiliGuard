package main

import (
	"context"
	"crypto/aes"
	"crypto/cipher"
	"crypto/rand"
	"database/sql"
	_ "embed"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strconv"
	"time"

	_ "modernc.org/sqlite"
)

//go:embed schema.sql
var schema string

type store struct {
	db    *sql.DB
	vault cipher.AEAD
	dir   string
}

func openStore(dir string) (*store, error) {
	if err := os.MkdirAll(dir, 0700); err != nil {
		return nil, err
	}
	keyPath := filepath.Join(dir, "session.key")
	key, err := os.ReadFile(keyPath)
	if errors.Is(err, os.ErrNotExist) {
		key = make([]byte, 32)
		if _, err = rand.Read(key); err != nil {
			return nil, err
		}
		f, e := os.OpenFile(keyPath, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0600)
		if e != nil {
			return nil, e
		}
		_, err = f.Write(key)
		closeErr := f.Close()
		if err == nil {
			err = closeErr
		}
	}
	if err != nil {
		return nil, err
	}
	if len(key) != 32 {
		return nil, errors.New("会话密钥长度无效")
	}
	block, err := aes.NewCipher(key)
	if err != nil {
		return nil, err
	}
	vault, err := cipher.NewGCM(block)
	if err != nil {
		return nil, err
	}
	db, err := sql.Open("sqlite", filepath.Join(dir, "biliguard.db"))
	if err != nil {
		return nil, err
	}
	db.SetMaxOpenConns(1)
	db.SetMaxIdleConns(1)
	if _, err = db.Exec("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA busy_timeout=5000; PRAGMA foreign_keys=ON;"); err != nil {
		db.Close()
		return nil, err
	}
	var version int
	if err = db.QueryRow("PRAGMA user_version").Scan(&version); err != nil || version > 6 {
		db.Close()
		return nil, errors.New("不支持当前数据库版本")
	}
	s := &store{db: db, vault: vault, dir: dir}
	if version > 0 && version < 6 {
		prefix := "before-blacklist-v6-"
		if version < 5 {
			prefix = "before-cleaner-v5-"
		}
		if _, err = s.backupSnapshot(prefix); err != nil {
			db.Close()
			return nil, err
		}
	}
	if err = s.tx(context.Background(), func(tx *sql.Tx) error {
		if _, e := tx.Exec(schema); e != nil {
			return e
		}
		if version < 2 {
			for _, statement := range []string{
				"ALTER TABLE scan_tasks ADD COLUMN origin TEXT NOT NULL DEFAULT 'manual'",
				"ALTER TABLE scan_threads ADD COLUMN missing INTEGER NOT NULL DEFAULT 0",
				"UPDATE scan_tasks SET status='queued',error='',updated=unixepoch() WHERE status='failed' AND error LIKE '二级评论已到末页，但唯一评论数 % 少于接口报告的 %'",
				"PRAGMA user_version=2",
			} {
				if _, e := tx.Exec(statement); e != nil {
					return e
				}
			}
			if version == 1 {
				if e := audit(tx, "升级扫描断点", "旧版因二级评论参考总数差额停止的任务已重新排队"); e != nil {
					return e
				}
			}
		}
		if version < 3 {
			if _, e := tx.Exec("ALTER TABLE blacklist_candidates ADD COLUMN active INTEGER NOT NULL DEFAULT 1; PRAGMA user_version=3;"); e != nil {
				return e
			}
		}
		if version < 5 {
			if _, e := tx.Exec(`INSERT INTO detection_versions(config,created) VALUES(json_object('mode',?,'threshold',?,'commit',?),?);
 UPDATE blacklist_candidates SET active=0;
 UPDATE detection_runs SET status='superseded' WHERE status IN ('ready','running');
 PRAGMA user_version=5`, cleanerMode, cleanerThreshold, cleanerRevision, now()); e != nil {
				return e
			}
		}
		if version < 6 {
			if _, e := tx.Exec("PRAGMA user_version=6"); e != nil {
				return e
			}
		}
		if _, e := tx.Exec("UPDATE follow_sync_runs SET status='failed',finished=?,error='程序重启，同步中断' WHERE status='running'", now()); e != nil {
			return e
		}
		if _, e := tx.Exec("UPDATE scan_tasks SET status='queued' WHERE status='running'"); e != nil {
			return e
		}
		if _, e := tx.Exec("UPDATE account_actions SET status='unknown',detail='程序重启，须核验真实关系' WHERE status='pending'"); e != nil {
			return e
		}
		if _, e := tx.Exec("INSERT INTO settings(key,value) VALUES('automatic','0') ON CONFLICT(key) DO UPDATE SET value='0'"); e != nil {
			return e
		}
		return nil
	}); err != nil {
		db.Close()
		return nil, err
	}
	return s, nil
}
func now() int64 { return time.Now().Unix() }
func (s *store) tx(ctx context.Context, work func(*sql.Tx) error) error {
	tx, err := s.db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer tx.Rollback()
	if err = work(tx); err != nil {
		return err
	}
	return tx.Commit()
}

type executor interface {
	Exec(string, ...any) (sql.Result, error)
}

func audit(e executor, action, detail string) error {
	_, err := e.Exec("INSERT INTO operation_logs(action,detail,time) VALUES(?,?,?)", action, detail, now())
	return err
}
func (s *store) saveSession(ctx context.Context, n nav, c credential) error {
	plain, err := json.Marshal(c)
	if err != nil {
		return err
	}
	nonce := make([]byte, s.vault.NonceSize())
	if _, err = rand.Read(nonce); err != nil {
		return err
	}
	data := s.vault.Seal(nonce, nonce, plain, []byte(num(n.MID)))
	return s.tx(ctx, func(tx *sql.Tx) error {
		if _, e := tx.Exec("INSERT OR REPLACE INTO account_sessions(slot,owner,name,face,encrypted) VALUES(1,?,?,?,?)", n.MID, n.Name, n.Face, data); e != nil {
			return e
		}
		if _, e := tx.Exec("UPDATE settings SET value='0' WHERE key='automatic'"); e != nil {
			return e
		}
		return audit(tx, "登录", num(n.MID))
	})
}
func (s *store) session() (nav, credential, error) {
	var n nav
	var c credential
	var data []byte
	err := s.db.QueryRow("SELECT owner,name,face,encrypted FROM account_sessions WHERE slot=1").Scan(&n.MID, &n.Name, &n.Face, &data)
	if errors.Is(err, sql.ErrNoRows) {
		return n, c, nil
	}
	if err != nil {
		return n, c, err
	}
	size := s.vault.NonceSize()
	if len(data) < size {
		return n, c, errors.New("登录会话损坏")
	}
	p, err := s.vault.Open(nil, data[:size], data[size:], []byte(num(n.MID)))
	if err == nil {
		err = json.Unmarshal(p, &c)
	}
	if err != nil || c.UID != num(n.MID) || c.Session == "" || c.CSRF == "" {
		return n, credential{}, errors.New("登录会话无法验证，请重新扫码")
	}
	n.Logged = true
	return n, c, nil
}
func (s *store) integer(key string, fallback int) int {
	var value string
	if s.db.QueryRow("SELECT value FROM settings WHERE key=?", key).Scan(&value) != nil {
		return fallback
	}
	n, err := strconv.Atoi(value)
	if err != nil {
		return fallback
	}
	return n
}
func (s *store) query(q string, args ...any) ([]map[string]any, error) {
	rows, err := s.db.Query(q, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	cols, err := rows.Columns()
	if err != nil {
		return nil, err
	}
	result := []map[string]any{}
	for rows.Next() {
		values := make([]any, len(cols))
		dest := make([]any, len(cols))
		for i := range values {
			dest[i] = &values[i]
		}
		if err = rows.Scan(dest...); err != nil {
			return nil, err
		}
		row := make(map[string]any, len(cols))
		for i, k := range cols {
			row[k] = values[i]
		}
		result = append(result, row)
	}
	return result, rows.Err()
}
func (s *store) backup() error {
	name, err := s.backupSnapshot("")
	if err != nil {
		return err
	}
	return audit(s.db, "数据库备份", filepath.Base(name))
}
func (s *store) backupSnapshot(prefix string) (string, error) {
	dir := filepath.Join(s.dir, "backups")
	if err := os.MkdirAll(dir, 0700); err != nil {
		return "", err
	}
	name := filepath.Join(dir, prefix+time.Now().Format("20060102-150405.000000000")+".db")
	if _, err := s.db.Exec("VACUUM INTO ?", name); err != nil {
		return "", fmt.Errorf("SQLite 备份失败: %w", err)
	}
	return name, nil
}
