package main

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
)

type scanSpeed struct {
	Key      string `json:"key"`
	Label    string `json:"label"`
	Workers  int    `json:"workers"`
	Interval int    `json:"interval_ms"`
}

var scanSpeeds = []scanSpeed{
	{Key: "low", Label: "低占用", Workers: 1, Interval: 1600},
	{Key: "balanced", Label: "均衡", Workers: 2, Interval: 800},
	{Key: "fast", Label: "较快", Workers: 4, Interval: 500},
}

func currentSpeed(workers, interval int) scanSpeed {
	for _, preset := range scanSpeeds {
		if preset.Workers == workers && preset.Interval == interval {
			return preset
		}
	}
	return scanSpeed{Key: "custom", Label: "自定义", Workers: workers, Interval: interval}
}

func (a *app) setScanSpeed(ctx context.Context, key string) (scanSpeed, error) {
	for _, preset := range scanSpeeds {
		if preset.Key != key {
			continue
		}
		err := a.tx(ctx, func(tx *sql.Tx) error {
			if _, err := tx.Exec("INSERT OR REPLACE INTO settings VALUES('workers',?),('interval_ms',?)", preset.Workers, preset.Interval); err != nil {
				return err
			}
			return audit(tx, "切换扫描速度", fmt.Sprintf("%s，%d 个任务，%d 毫秒", preset.Label, preset.Workers, preset.Interval))
		})
		return preset, err
	}
	return scanSpeed{}, errors.New("扫描速度档位无效")
}
