package main

// Go port of the MIT-licensed dafeiyu-cleaner offline detector.
// See third_party and reports/detection_research.md for notices and pinned commits.
import (
	"regexp"
	"strconv"
	"strings"
	"unicode/utf16"
	"unicode/utf8"
)

const jsSpaces = `\x09-\x0D \x{00A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}`

var jsWhitespace = regexp.MustCompile(`^[` + jsSpaces + `]$`)

func isJSSpace(r rune) bool       { return jsWhitespace.MatchString(string(r)) }
func trimJSSpace(s string) string { return strings.TrimFunc(s, isJSSpace) }
func jsLen(s string) int {
	n := 0
	for _, r := range s {
		n++
		if r > 0xffff {
			n++
		}
	}
	return n
}
func jsPrefix(s string, limit int) string {
	n := 0
	for i, r := range s {
		n++
		if r > 0xffff {
			n++
		}
		if n > limit {
			return s[:i]
		}
	}
	return s
}

type weightedPattern struct {
	id, pattern, label string
	re                 *regexp.Regexp
	weight, cap        int
}

var fishExcluded = []string{"塘", "鱼", "子", "身", "来", "就", "质", "周", "期", "月", "年", "次", "地", "人", "片", "视频"}

func cleanerPattern(id, raw, flags string, weight int, name string, cap int) weightedPattern {
	pattern := raw
	switch id {
	case "name-6":
		pattern = strings.Replace(pattern, `(鲸|鱼)\1`, `(?:鲸鲸|鱼鱼)`, 1)
	case "text-1":
		pattern = strings.Replace(pattern, `(?!塘|鱼|子|身|来|就|质|周|期|月|年|次|地|人|片|视频)`, "", 1)
	case "text-9":
		pattern = strings.Replace(pattern, `(?!\d)`, "", 1)
	case "text-11":
		pattern = strings.Replace(pattern, `(?![:\d])`, "", 1)
	}
	return weightedPattern{id: id, pattern: raw, label: name, re: regexp.MustCompile(jsPattern(pattern, flags)), weight: weight, cap: cap}
}
func jsPattern(raw, flags string) string {
	raw = strings.ReplaceAll(raw, `[\s\S]`, `[\x{0}-\x{10ffff}]`)
	var out strings.Builder
	if flags != "" {
		out.WriteString("(?" + flags + ")")
	}
	inClass := false
	for i := 0; i < len(raw); i++ {
		ch := raw[i]
		switch {
		case ch == '\\' && i+1 < len(raw):
			i++
			switch raw[i] {
			case 's':
				if !inClass {
					out.WriteByte('[')
				}
				out.WriteString(jsSpaces)
				if !inClass {
					out.WriteByte(']')
				}
			case 'S':
				out.WriteString("[^" + jsSpaces + "]")
			default:
				out.WriteByte('\\')
				out.WriteByte(raw[i])
			}
		case ch == '[':
			inClass = true
			out.WriteByte(ch)
		case ch == ']':
			inClass = false
			out.WriteByte(ch)
		case ch == '.' && !inClass && !strings.Contains(flags, "s"):
			out.WriteString(`[^\r\n\x{2028}\x{2029}]`)
		default:
			out.WriteByte(ch)
		}
	}
	return out.String()
}
func (p weightedPattern) matches(text string) (hit string, count int) {
	for pos := 0; pos <= len(text); {
		loc := p.re.FindStringIndex(text[pos:])
		if loc == nil {
			break
		}
		start, end := pos+loc[0], pos+loc[1]
		matched, rest := text[start:end], text[end:]
		valid := true
		switch p.id {
		case "text-1":
			if matched == "本鱼" {
				for _, exclusion := range fishExcluded {
					if strings.HasPrefix(rest, exclusion) {
						valid = false
						break
					}
				}
			}
		case "text-9", "text-11":
			valid = rest == "" || ((rest[0] < '0' || rest[0] > '9') && (p.id != "text-11" || rest[0] != ':'))
		case "human-2":
			valid = jsLen(text) <= 10
		}
		if valid {
			if count == 0 {
				hit = jsPrefix(matched, 16)
			}
			count++
			if p.cap == 0 {
				return hit, count
			}
		}
		if !valid || end <= pos {
			if start >= len(text) {
				break
			}
			_, n := utf8.DecodeRuneInString(text[start:])
			pos = start + n
		} else {
			pos = end
		}
	}
	return hit, count
}

type scoreDetail struct {
	ID      string `json:"id"`
	Label   string `json:"label"`
	Group   string `json:"group"`
	Weight  int    `json:"weight"`
	Hit     string `json:"hit,omitempty"`
	Pattern string `json:"pattern,omitempty"`
}
type sourceScore struct {
	Score     int `json:"score"`
	Raw       int `json:"raw"`
	Text      int `json:"text"`
	total     int
	threshold int
	Signals   []scoreDetail `json:"signals"`
}
type cleanerContext struct {
	topCount, priorPages, calledOut int
	isUP                            bool
}

var (
	cleanerInvisible = strings.NewReplacer("\u200b", "", "\u200c", "", "\u200d", "", "\u200e", "", "\u200f", "", "\u2060", "", "\ufeff", "", "\u00a0", " ", "\u3000", " ")
	cleanerMention   = regexp.MustCompile(jsPattern(`@([^\s@:：，,。！!?？]{1,24})`, ""))
	cleanerLead      = regexp.MustCompile(jsPattern(`^\s*@([^\s@:：，,。！!?？]{1,24})\s*([\s\S]*)$`, ""))
	cleanerEmoji     = regexp.MustCompile(`\[[^\]]{1,12}\]`)
	cleanerFiller    = regexp.MustCompile(jsPattern(`的|の|家|大|小|肥|鱼|鲸|娘|蓝色|蓝|白饭|吃|爱|不|是|之|[\s_\-—·・.\d]`, ""))
)

func cleanerOwnerLink(name, mention string) bool {
	if name == "" || mention == "" {
		return false
	}
	if name == mention {
		return true
	}
	core := utf16.Encode([]rune(cleanerFiller.ReplaceAllString(name, "")))
	if len(core) == 1 {
		return core[0] >= '一' && core[0] <= '龥' && strings.ContainsRune(mention, rune(core[0]))
	}
	for i := 0; i+1 < len(core); i++ {
		if strings.Contains(mention, string(utf16.Decode(core[i:i+2]))) {
			return true
		}
	}
	return false
}

func cleanerGroup(text, group string, rules []weightedPattern, details *[]scoreDetail, disabled map[string]bool) int {
	sum := 0
	for _, p := range rules {
		if disabled[p.id] {
			continue
		}
		hit, count := p.matches(text)
		if count == 0 {
			continue
		}
		w := p.weight
		if p.cap != 0 {
			w = min(p.cap, w*count)
		}
		sum += w
		*details = append(*details, scoreDetail{p.id, p.label, group, w, hit, p.pattern})
	}
	return sum
}
func scoreCleanerText(sample detectionSample, details *[]scoreDetail, disabled map[string]bool) int {
	body := cleanerInvisible.Replace(sample.Text)
	score := cleanerGroup(body, "text", cleanerTEXT, details, disabled)
	bump := func(id, label string, weight int) {
		if disabled[id] {
			return
		}
		score += weight
		*details = append(*details, scoreDetail{ID: id, Label: label, Group: "text", Weight: weight})
	}
	if strings.Contains(body, "@") {
		for _, m := range cleanerMention.FindAllStringSubmatch(body, -1) {
			if cleanerOwnerLink(sample.Nickname, m[1]) {
				bump("owner-link", "昵称与被 @ 对象有重合", 25)
				break
			}
		}
		if !sample.IsReply && !strings.HasPrefix(body, "回复") {
			if m := cleanerLead.FindStringSubmatch(body); m != nil {
				rest := trimJSSpace(cleanerEmoji.ReplaceAllString(m[2], ""))
				if rest == "" {
					bump("lead-empty", "开头只 @ 一个人", 15)
				} else if jsLen(rest) >= 14 {
					bump("lead-long", "开头 @ 一个人后长篇说明", 20)
				}
			}
		}
	}
	n := jsLen(cleanerEmoji.ReplaceAllString(body, ""))
	if n > 150 {
		bump("long-150", "评论超过 150 字符", 8)
	} else if n > 70 {
		bump("long-70", "评论超过 70 字符", 4)
	}
	if score < 40 {
		score += cleanerGroup(body, "human", cleanerHUMAN, details, disabled)
	}
	return min(75, max(-20, score))
}
func judgeCleaner(sample detectionSample, history []detectionSample, ctx cleanerContext) sourceScore {
	return evaluateCleaner(sample, history, ctx, ruleConfiguration{Threshold: cleanerThreshold})
}

func evaluateCleaner(sample detectionSample, history []detectionSample, ctx cleanerContext, cfg ruleConfiguration) sourceScore {
	var result sourceScore
	result.threshold = cfg.Threshold
	disabled := cfg.disabled
	name := cleanerInvisible.Replace(sample.Nickname)
	sum := cleanerGroup(name, "name", cleanerNAME, &result.Signals, disabled)
	bump := func(id, label, group string, weight int) {
		if disabled[id] {
			return
		}
		sum += weight
		result.Signals = append(result.Signals, scoreDetail{ID: id, Label: label, Group: group, Weight: weight})
	}
	if sum == 0 && strings.Contains(name, "鱼") {
		bump("name-fish", "昵称里有鱼", "name", 8)
	}
	sum = min(55, sum) + min(40, cleanerGroup(cleanerInvisible.Replace(sample.Signature), "sign", cleanerSIGN, &result.Signals, disabled))
	{
		level := 0
		if sample.Level != nil {
			level = *sample.Level
		}
		if level <= 2 {
			bump("level-low", "Lv"+strconv.Itoa(level)+" 新号", "level", 14)
		} else if level == 3 {
			bump("level-three", "Lv3 账号", "level", 6)
		} else if level >= 6 {
			bump("level-high", "Lv6 账号", "level", -10)
		}
	}
	if sample.Verify != nil && (*sample.Verify == 0 || *sample.Verify == 1) {
		bump("verify", "有官方认证", "verify", -25)
	}
	if sample.VIP != nil && *sample.VIP > 0 {
		bump("vip", "开通大会员", "vip", -6)
	}
	if sample.AvatarBlue != nil {
		if *sample.AvatarBlue >= 0.4 {
			bump("avatar-high", "头像大面积鲸鱼蓝", "avatar", 22)
		} else if *sample.AvatarBlue >= 0.25 {
			bump("avatar-medium", "头像蓝得可疑", "avatar", 12)
		}
	}
	var best []scoreDetail
	result.Text = scoreCleanerText(sample, &best, disabled)
	textSum := max(0, result.Text)
	for _, prior := range history {
		var clues []scoreDetail
		score := scoreCleanerText(prior, &clues, disabled)
		textSum += max(0, score)
		if score > result.Text || len(best) == 0 {
			result.Text, best = score, clues
		}
	}
	sum += result.Text
	result.Signals = append(result.Signals, best...)
	for i, rule := range cfg.Custom {
		for j := 0; j <= len(history); j++ {
			comment := sample.Text
			if j > 0 {
				comment = history[j-1].Text
			}
			hit := rule.expression.FindString(cleanerInvisible.Replace(comment))
			if hit != "" {
				sum += rule.Weight
				result.Signals = append(result.Signals, scoreDetail{ID: "custom-" + strconv.Itoa(i+1), Label: rule.Name, Group: "custom", Weight: rule.Weight, Hit: hit, Pattern: rule.Pattern})
				break
			}
		}
	}
	if ctx.topCount >= 3 {
		bump("repeat-page", "同页多条一级评论", "repeat", min(15, 5*(ctx.topCount-1)))
	}
	if len(history) > 0 && textSum-max(0, result.Text) >= 20 {
		bump("repeat-style", "同页其他评论亦命中", "repeat", 8)
	}
	if ctx.isUP {
		bump("up", "UP 主本人", "up", -40)
	}
	if ctx.calledOut > 0 {
		bump("callout", "其他用户点名", "callout", min(20, 12+4*(ctx.calledOut-1)))
	}
	result.total = sum
	result.Raw = max(0, min(sum, 99))
	addCleanerPrior(&result, ctx.priorPages, disabled)
	return result
}

func addCleanerPrior(score *sourceScore, pages int, disabled map[string]bool) {
	bonus := 0
	if pages >= 2 && !disabled["prior-pages"] {
		bonus = min(30, 10+pages*6)
		score.Signals = append(score.Signals, scoreDetail{ID: "prior-pages", Label: "其他页面历史记录", Group: "history", Weight: bonus})
	} else if pages == 1 && !disabled["prior-once"] {
		bonus = 10
		score.Signals = append(score.Signals, scoreDetail{ID: "prior-once", Label: "一个页面的历史记录", Group: "history", Weight: bonus})
	}
	score.Score = max(0, min(score.total+bonus, 99))
}
