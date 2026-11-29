package main

import (
	"encoding/json"
	"errors"
	"fmt"
	"strconv"
)

func readBiliID(raw json.RawMessage) (int64, error) {
	if len(raw) == 0 || string(raw) == "null" {
		return 0, nil
	}
	value := string(raw)
	if raw[0] == '"' {
		if err := json.Unmarshal(raw, &value); err != nil {
			return 0, err
		}
		if value == "" {
			return 0, nil
		}
	}
	id, err := strconv.ParseInt(value, 10, 64)
	if err != nil || id < 0 {
		return 0, errors.New("评论 ID 字段无效")
	}
	return id, nil
}
func (c *comment) UnmarshalJSON(data []byte) error {
	type stored comment
	in := struct {
		*stored
		RPID    json.RawMessage `json:"rpid"`
		RPIDStr json.RawMessage `json:"rpid_str"`
		MID     json.RawMessage `json:"mid"`
		MIDStr  json.RawMessage `json:"mid_str"`
		Root    json.RawMessage `json:"root"`
		RootStr json.RawMessage `json:"root_str"`
	}{stored: (*stored)(c)}
	if err := json.Unmarshal(data, &in); err != nil {
		return err
	}
	assign := func(target *int64, values ...json.RawMessage) error {
		*target = 0
		for _, raw := range values {
			id, err := readBiliID(raw)
			if err != nil {
				return err
			}
			if id == 0 {
				continue
			}
			if *target != 0 && *target != id {
				return fmt.Errorf("评论响应中同一字段的 ID 不一致")
			}
			*target = id
		}
		return nil
	}
	if err := assign(&c.ID, in.RPID, in.RPIDStr); err != nil {
		return err
	}
	if err := assign(&c.MID, in.MID, in.MIDStr, c.Member.AuthorID); err != nil {
		return err
	}
	return assign(&c.Root, in.Root, in.RootStr)
}
