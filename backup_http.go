package main

import (
	"errors"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
)

var backupName = regexp.MustCompile(`^(?:(?:automatic|manual|before-workbench-v7|before-blacklist-v6|before-cleaner-v5)-)?[0-9]{8}-[0-9]{6}\.[0-9]{9}\.db$`)

func (a *app) listBackups(w http.ResponseWriter, r *http.Request) error {
	type backupFile struct {
		Name string `json:"name"`
		Size int64  `json:"size"`
		Time int64  `json:"time"`
		Type string `json:"type"`
	}
	files := []backupFile{}
	entries, err := os.ReadDir(filepath.Join(a.dir, "backups"))
	if err != nil && !errors.Is(err, os.ErrNotExist) {
		return err
	}
	for _, entry := range entries {
		name := entry.Name()
		if !entry.Type().IsRegular() || !backupName.MatchString(name) {
			continue
		}
		info, err := entry.Info()
		if err != nil {
			continue
		}
		kind := "旧版"
		switch {
		case strings.HasPrefix(name, "automatic-"):
			kind = "自动"
		case strings.HasPrefix(name, "manual-"):
			kind = "手动"
		case strings.HasPrefix(name, "before-"):
			kind = "升级前"
		}
		files = append(files, backupFile{Name: name, Size: info.Size(), Time: info.ModTime().Unix(), Type: kind})
	}
	slices.SortFunc(files, func(x, y backupFile) int {
		switch {
		case x.Time > y.Time:
			return -1
		case x.Time < y.Time:
			return 1
		default:
			return strings.Compare(y.Name, x.Name)
		}
	})
	return send(w, files)
}

func (a *app) downloadBackup(w http.ResponseWriter, r *http.Request) error {
	name := r.PathValue("name")
	if !backupName.MatchString(name) {
		return errors.New("备份文件名无效")
	}
	path := filepath.Join(a.dir, "backups", name)
	info, err := os.Lstat(path)
	if err != nil || !info.Mode().IsRegular() {
		return errors.New("备份文件不存在")
	}
	file, err := os.Open(path)
	if err != nil {
		return errors.New("无法打开备份")
	}
	defer file.Close()
	w.Header().Set("Content-Type", "application/octet-stream")
	w.Header().Set("Content-Disposition", "attachment; filename="+name)
	http.ServeContent(w, r, name, info.ModTime(), file)
	return nil
}
