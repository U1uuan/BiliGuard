package main

import (
	"database/sql"
	"encoding/json"
	"errors"
	"net/http"
	"regexp"
	"slices"
	"strings"
)

type customRule struct {
	Name       string `json:"name"`
	Pattern    string `json:"pattern"`
	Kind       string `json:"kind"`
	Weight     int    `json:"weight"`
	expression *regexp.Regexp
}

type ruleConfiguration struct {
	Threshold    int          `json:"threshold"`
	Disabled     []string     `json:"disabled"`
	Custom       []customRule `json:"custom"`
	Avatar       bool         `json:"avatar"`
	Fingerprints bool         `json:"fingerprints"`
	disabled     map[string]bool
}

func extraCleanerRules() []engineRule {
	return []engineRule{
		{"name-fish", "昵称含鱼", "", 8}, {"level-low", "低等级", "", 14}, {"level-three", "三级账号", "", 6}, {"level-high", "六级账号", "", -10},
		{"verify", "官方认证", "", -25}, {"vip", "大会员", "", -6}, {"avatar-high", "头像蓝色占比高", "", 22}, {"avatar-medium", "头像蓝色占比中等", "", 12},
		{"owner-link", "昵称与被提及对象重合", "", 25}, {"lead-empty", "开头仅提及一个账号", "", 15}, {"lead-long", "开头提及账号后长篇说明", "", 20},
		{"long-150", "评论超过 150 字符", "", 8}, {"long-70", "评论超过 70 字符", "", 4},
		{"repeat-page", "同页多条一级评论", "", 15}, {"repeat-style", "同页其他评论命中", "", 8}, {"up", "UP 主本人", "", -40},
		{"callout", "其他用户点名", "", 20}, {"prior-pages", "多个视频已有命中", "", 30}, {"prior-once", "一个视频已有命中", "", 10},
	}
}

func (c *ruleConfiguration) prepare() error {
	if c.Threshold < 25 || c.Threshold > 99 || len(c.Custom) > 20 || len(c.Disabled) > 100 {
		return errors.New("阈值需在 25 至 99 分之间，自定义规则最多 20 条")
	}
	if c.Disabled == nil {
		c.Disabled = []string{}
	}
	if c.Custom == nil {
		c.Custom = []customRule{}
	}
	c.disabled = make(map[string]bool, len(c.Disabled))
	catalog := engineCatalog()
	for _, id := range c.Disabled {
		if !slices.ContainsFunc(catalog, func(rule engineRule) bool { return rule.ID == id }) {
			return errors.New("存在无法识别的规则编号")
		}
		c.disabled[id] = true
	}
	for i := range c.Custom {
		rule := &c.Custom[i]
		rule.Name = strings.TrimSpace(rule.Name)
		if rule.Name == "" || len(rule.Name) > 150 || len(rule.Pattern) > 500 || strings.TrimSpace(rule.Pattern) == "" || rule.Weight < -25 || rule.Weight > 25 || rule.Weight == 0 {
			return errors.New("自定义规则需包含名称、有效表达式和非零分值（-25 至 25）")
		}
		pattern := rule.Pattern
		switch rule.Kind {
		case "keyword":
			pattern = "(?i)" + regexp.QuoteMeta(pattern)
		case "regex":
		default:
			return errors.New("自定义规则类型无效")
		}
		expression, err := regexp.Compile(pattern)
		if err != nil || expression.MatchString("") {
			return errors.New("正则表达式无效，或能够命中空文本")
		}
		rule.expression = expression
	}
	return nil
}

func loadRuleConfiguration(q interface{ QueryRow(string, ...any) *sql.Row }) (int64, ruleConfiguration, error) {
	var version int64
	var raw string
	cfg := ruleConfiguration{Threshold: cleanerThreshold, Disabled: []string{}, Custom: []customRule{}}
	err := q.QueryRow("SELECT id,config FROM detection_versions ORDER BY id DESC LIMIT 1").Scan(&version, &raw)
	if err != nil {
		return 0, cfg, err
	}
	if err = json.Unmarshal([]byte(raw), &cfg); err == nil {
		err = cfg.prepare()
	}
	return version, cfg, err
}

func (a *app) updateDetector(w http.ResponseWriter, r *http.Request) error {
	var cfg ruleConfiguration
	if err := decode(w, r, &cfg); err != nil {
		return err
	}
	if err := cfg.prepare(); err != nil {
		return err
	}
	raw, err := json.Marshal(cfg)
	if err != nil {
		return err
	}
	a.accounts.Lock()
	defer a.accounts.Unlock()
	changed := false
	err = a.tx(r.Context(), func(tx *sql.Tx) error {
		_, current, err := loadRuleConfiguration(tx)
		if err != nil {
			return err
		}
		if slices.Equal(current.Disabled, cfg.Disabled) && current.Threshold == cfg.Threshold &&
			current.Avatar == cfg.Avatar && current.Fingerprints == cfg.Fingerprints &&
			slices.EqualFunc(current.Custom, cfg.Custom, func(a, b customRule) bool {
				return a.Name == b.Name && a.Pattern == b.Pattern && a.Kind == b.Kind && a.Weight == b.Weight
			}) {
			return nil
		}
		if _, err = tx.Exec(`INSERT INTO detection_versions(config,created) VALUES(?,?);
 UPDATE blacklist_candidates SET active=0;
 UPDATE detection_runs SET status='superseded' WHERE status IN ('ready','running');
 INSERT OR REPLACE INTO settings VALUES('automatic','0')`, string(raw), now()); err != nil {
			return err
		}
		changed = true
		return audit(tx, "更新检测规则", "历史判定保留，自动拉黑已关闭")
	})
	if err != nil {
		return err
	}
	if changed {
		a.autoArmed.Store(false)
	}
	return a.detectorSettings(w, r)
}
