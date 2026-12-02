use crate::{
    catalog,
    storage::{Context, error, get, put},
};
use biliguard_contract::*;
use regex::Regex;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{collections::HashSet, sync::LazyLock};

pub(crate) const REVISION: &str = "32866038316f81d77557f20a213b8c3723bf9ce0";
pub(crate) const SOURCE: &str = "https://github.com/liyupi/dafeiyu-cleaner/blob/32866038316f81d77557f20a213b8c3723bf9ce0/dafeiyu-cleaner/src/detector.js";
const SPACE: &str =
    r"\x09-\x0D \x{00A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}";

fn js_pattern(raw: &str, flags: &str) -> Regex {
    let raw = raw.replace(r"[\s\S]", r"[\x{0}-\x{10ffff}]");
    let mut s = String::new();
    if !flags.is_empty() {
        s.push_str(&format!("(?{flags})"));
    }
    let mut in_class = false;
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some('s') => {
                    if !in_class {
                        s.push('[');
                    }
                    s.push_str(SPACE);
                    if !in_class {
                        s.push(']');
                    }
                }
                Some('S') => s.push_str(&format!("[^{SPACE}]")),
                Some('d') => s.push_str(if in_class { "0-9" } else { "[0-9]" }),
                Some('b') if !in_class => s.push_str(r"(?-u:\b)"),
                Some(c) => {
                    s.push('\\');
                    s.push(c);
                }
                None => s.push('\\'),
            },
            '[' => {
                in_class = true;
                s.push(ch);
            }
            ']' => {
                in_class = false;
                s.push(ch);
            }
            '.' if !in_class && !flags.contains('s') => s.push_str(r"[^\r\n\x{2028}\x{2029}]"),
            _ => s.push(ch),
        }
    }
    Regex::new(&s).unwrap_or_else(|e| panic!("Cleaner regex {raw}: {e}"))
}
struct Pattern {
    id: &'static str,
    raw: &'static str,
    label: &'static str,
    weight: i32,
    cap: i32,
    re: Regex,
}
static PATTERNS: LazyLock<Vec<Pattern>> = LazyLock::new(|| {
    catalog::PATTERNS
        .iter()
        .map(|&(id, raw, flags, weight, label, cap)| {
            let pattern = match id {
                "name-6" => raw.replace(r"(鲸|鱼)\1", "(?:鲸鲸|鱼鱼)"),
                "text-1" => {
                    raw.replace("(?!塘|鱼|子|身|来|就|质|周|期|月|年|次|地|人|片|视频)", "")
                }
                "text-9" => raw.replace(r"(?!\d)", ""),
                "text-11" => raw.replace(r"(?![:\d])", ""),
                _ => raw.to_owned(),
            };
            Pattern {
                id,
                raw,
                label,
                weight,
                cap,
                re: js_pattern(&pattern, flags),
            }
        })
        .collect()
});
static MENTION: LazyLock<Regex> =
    LazyLock::new(|| js_pattern(r"@([^\s@:：，,。！!?？]{1,24})", ""));
static LEAD: LazyLock<Regex> =
    LazyLock::new(|| js_pattern(r"^\s*@([^\s@:：，,。！!?？]{1,24})\s*([\s\S]*)$", ""));
static EMOJI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[[^\]]{1,12}\]").unwrap());
static FILLER: LazyLock<Regex> = LazyLock::new(|| {
    js_pattern(
        r"的|の|家|大|小|肥|鱼|鲸|娘|蓝色|蓝|白饭|吃|爱|不|是|之|[\s_\-—·・.\d]",
        "",
    )
});
static JS_SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("[{SPACE}]")).unwrap());
static REPLY: LazyLock<Regex> =
    LazyLock::new(|| js_pattern(r"^回复\s*@([^\s:：]{1,24})\s*[:：]?\s*([\s\S]*)$", ""));
static CALLOUT: LazyLock<Regex> = LazyLock::new(|| {
    js_pattern(
        r"大?肥鱼|肥鲸|人机|鱼小弟|回去干活|回家吃白饭|是\s*(?:AI|ai|bot|机器人)|(?:AI|ai|bot|机器人)(?:吧|吗|是吧|无疑|实锤)|别刷了|又是你|ds\s*味|deepseek\s*味",
        "i",
    )
});

fn js_len(s: &str) -> usize {
    s.encode_utf16().count()
}
fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| JS_SPACE.is_match(c.encode_utf8(&mut [0; 4])))
}
fn js_prefix(s: &str, limit: usize) -> String {
    let mut n = 0;
    s.chars()
        .take_while(|c| {
            n += c.len_utf16();
            n <= limit
        })
        .collect()
}
pub(crate) fn normalize(s: &str) -> String {
    s.chars()
        .filter_map(|c| match c {
            '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{200e}' | '\u{200f}' | '\u{2060}'
            | '\u{feff}' => None,
            '\u{a0}' | '\u{3000}' => Some(' '),
            _ => Some(c),
        })
        .collect()
}
fn owner_link(name: &str, mentioned: &str) -> bool {
    if name.is_empty() || mentioned.is_empty() {
        return false;
    }
    if name == mentioned {
        return true;
    }
    let core: Vec<_> = FILLER.replace_all(name, "").encode_utf16().collect();
    if let [c] = core.as_slice() {
        return (0x4e00..=0x9fa5).contains(c)
            && mentioned.contains(char::from_u32(*c as u32).unwrap());
    }
    core.windows(2)
        .any(|p| mentioned.contains(&String::from_utf16_lossy(p)))
}

pub(crate) fn tag(class: DetectionClass) -> &'static str {
    match class {
        DetectionClass::AiConfirmed => "AI_CONFIRMED",
        DetectionClass::AiLikely => "AI_LIKELY",
        DetectionClass::HumanOriginal => "HUMAN_ORIGINAL",
        DetectionClass::Uncertain => "UNCERTAIN",
        DetectionClass::WeakMatch => "WEAK_MATCH",
        DetectionClass::NoEvidence => "NO_EVIDENCE",
    }
}
pub(crate) fn from_tag(tag: &str) -> DetectionClass {
    match tag {
        "AI_CONFIRMED" => DetectionClass::AiConfirmed,
        "AI_LIKELY" => DetectionClass::AiLikely,
        "HUMAN_ORIGINAL" => DetectionClass::HumanOriginal,
        "UNCERTAIN" => DetectionClass::Uncertain,
        "WEAK_MATCH" => DetectionClass::WeakMatch,
        _ => DetectionClass::NoEvidence,
    }
}
fn class(score: i32, threshold: i32) -> DetectionClass {
    if score >= threshold {
        DetectionClass::AiLikely
    } else if score >= 25.max(threshold - 25) {
        DetectionClass::Uncertain
    } else {
        DetectionClass::NoEvidence
    }
}
pub(crate) fn catalog() -> Vec<EngineRule> {
    catalog::PATTERNS
        .iter()
        .map(|&(id, raw, _, weight, label, _)| EngineRule {
            id: id.into(),
            label: label.into(),
            pattern: raw.into(),
            weight,
        })
        .chain(
            catalog::EXTRA
                .iter()
                .map(|&(id, label, weight)| EngineRule {
                    id: id.into(),
                    label: label.into(),
                    pattern: String::new(),
                    weight,
                }),
        )
        .collect()
}
pub(crate) struct Config {
    pub raw: RuleConfig,
    disabled: HashSet<String>,
    custom: Vec<Regex>,
}
impl Config {
    pub fn new(mut raw: RuleConfig) -> Result<Self> {
        let invalid = || {
            error(
                ErrorKind::InvalidInput,
                "检测器阈值、规则编号或自定义规则无效",
            )
        };
        if !(25..=99).contains(&raw.threshold) || raw.custom.len() > 20 || raw.disabled.len() > 100
        {
            return Err(invalid());
        }
        let known = catalog();
        let mut disabled = HashSet::new();
        for id in &raw.disabled {
            if !known.iter().any(|rule| rule.id == *id) {
                return Err(invalid());
            }
            disabled.insert(id.clone());
        }
        let mut custom = Vec::new();
        for rule in &mut raw.custom {
            rule.name = rule.name.trim().to_owned();
            if rule.name.is_empty()
                || rule.name.len() > 150
                || rule.pattern.trim().is_empty()
                || rule.pattern.len() > 500
                || !(-25..=25).contains(&rule.weight)
                || rule.weight == 0
            {
                return Err(invalid());
            }
            let pattern = match rule.kind {
                CustomRuleKind::Keyword => format!("(?i){}", regex::escape(&rule.pattern)),
                CustomRuleKind::Regex => rule.pattern.clone(),
            };
            let re = Regex::new(&pattern).map_err(|_| invalid())?;
            if re.is_match("") {
                return Err(invalid());
            }
            custom.push(re);
        }
        Ok(Self {
            raw,
            disabled,
            custom,
        })
    }

    #[cfg(test)]
    pub fn default_rules() -> Self {
        Self::new(RuleConfig {
            threshold: 60,
            disabled: Vec::new(),
            custom: Vec::new(),
            avatar: false,
            fingerprints: false,
        })
        .unwrap()
    }
    fn disabled(&self, id: &str) -> bool {
        self.disabled.contains(id)
    }
    pub fn json(&self) -> Value {
        json!({"threshold":self.raw.threshold,"disabled":self.raw.disabled,"avatar":self.raw.avatar,"fingerprints":self.raw.fingerprints,
            "custom":self.raw.custom.iter().map(|r|json!({"name":r.name,"pattern":r.pattern,"weight":r.weight,"kind":match r.kind {CustomRuleKind::Keyword=>"keyword",CustomRuleKind::Regex=>"regex"}})).collect::<Vec<_>>()})
    }
}
pub(crate) fn settings(db: &Connection) -> Result<(i64, Config)> {
    let (id, raw): (i64, String) = db
        .query_row(
            "SELECT id,config FROM detection_versions ORDER BY id DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .storage()?;
    let v: Value = serde_json::from_str(&raw).storage()?;
    let list = |k: &str| v[k].as_array().map(Vec::as_slice).unwrap_or_default();
    let custom = list("custom")
        .iter()
        .map(|r| CustomRule {
            name: r["name"].as_str().unwrap_or_default().into(),
            pattern: r["pattern"].as_str().unwrap_or_default().into(),
            kind: if r["kind"] == "keyword" {
                CustomRuleKind::Keyword
            } else {
                CustomRuleKind::Regex
            },
            weight: r["weight"].as_i64().unwrap_or_default() as i32,
        })
        .collect();
    Ok((
        id,
        Config::new(RuleConfig {
            threshold: v["threshold"].as_i64().unwrap_or(60) as i32,
            disabled: list("disabled")
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect(),
            custom,
            avatar: v["avatar"].as_bool().unwrap_or(false),
            fingerprints: v["fingerprints"].as_bool().unwrap_or(false),
        })?,
    ))
}
fn signal(id: &str, label: &str, group: &str, weight: i32) -> ScoreSignal {
    ScoreSignal {
        id: id.into(),
        label: label.into(),
        group: group.into(),
        weight,
        hit: None,
        pattern: None,
    }
}
fn bump(
    cfg: &Config,
    total: &mut i32,
    signals: &mut Vec<ScoreSignal>,
    id: &str,
    label: &str,
    group: &str,
    weight: i32,
) {
    if !cfg.disabled(id) {
        *total += weight;
        signals.push(signal(id, label, group, weight));
    }
}
fn group(text: &str, group: &str, cfg: &Config, signals: &mut Vec<ScoreSignal>) -> i32 {
    let mut total = 0;
    for p in PATTERNS
        .iter()
        .filter(|p| p.id.starts_with(group) && !cfg.disabled(p.id))
    {
        let mut offset = 0;
        let mut first = None;
        let mut count = 0;
        while let Some(m) = p.re.find(&text[offset..]) {
            let start = offset + m.start();
            let end = offset + m.end();
            let remainder = &text[end..];
            let valid = match p.id {
                "text-1" if m.as_str() == "本鱼" => ![
                    "塘", "鱼", "子", "身", "来", "就", "质", "周", "期", "月", "年", "次", "地",
                    "人", "片", "视频",
                ]
                .iter()
                .any(|x| remainder.starts_with(x)),
                "text-9" | "text-11" => !remainder
                    .as_bytes()
                    .first()
                    .is_some_and(|v| v.is_ascii_digit() || p.id == "text-11" && *v == b':'),
                "human-2" => js_len(text) <= 10,
                _ => true,
            };
            if valid {
                first.get_or_insert_with(|| js_prefix(m.as_str(), 16));
                count += 1;
                if p.cap == 0 {
                    break;
                }
            }
            offset = if !valid || end <= offset {
                match text[start..].chars().next() {
                    Some(c) => start + c.len_utf8(),
                    None => break,
                }
            } else {
                end
            };
        }
        if count == 0 {
            continue;
        }
        let weight = if p.cap == 0 {
            p.weight
        } else {
            p.cap.min(p.weight * count)
        };
        let mut detail = signal(p.id, p.label, group, weight);
        detail.hit = first.filter(|s| !s.is_empty());
        detail.pattern = Some(p.raw.into());
        signals.push(detail);
        total += weight;
    }
    total
}
fn text_score(text: &str, name: &str, reply: bool, cfg: &Config) -> (i32, Vec<ScoreSignal>) {
    let body = normalize(text);
    let mut details = Vec::new();
    let mut score = group(&body, "text", cfg, &mut details);
    if body.contains('@') {
        if MENTION
            .captures_iter(&body)
            .any(|m| owner_link(name, &m[1]))
        {
            bump(
                cfg,
                &mut score,
                &mut details,
                "owner-link",
                "昵称与被 @ 对象有重合",
                "text",
                25,
            );
        }
        if !reply
            && !body.starts_with("回复")
            && let Some(m) = LEAD.captures(&body)
        {
            let cleaned = EMOJI.replace_all(&m[2], "");
            let rest = js_trim(&cleaned);
            if rest.is_empty() {
                bump(
                    cfg,
                    &mut score,
                    &mut details,
                    "lead-empty",
                    "开头只 @ 一个人",
                    "text",
                    15,
                );
            } else if js_len(rest) >= 14 {
                bump(
                    cfg,
                    &mut score,
                    &mut details,
                    "lead-long",
                    "开头 @ 一个人后长篇说明",
                    "text",
                    20,
                );
            }
        }
    }
    let len = js_len(&EMOJI.replace_all(&body, ""));
    if len > 150 {
        bump(
            cfg,
            &mut score,
            &mut details,
            "long-150",
            "评论超过 150 字符",
            "text",
            8,
        );
    } else if len > 70 {
        bump(
            cfg,
            &mut score,
            &mut details,
            "long-70",
            "评论超过 70 字符",
            "text",
            4,
        );
    }
    if score < 40 {
        score += group(&body, "human", cfg, &mut details);
    }
    (score.clamp(-20, 75), details)
}

pub(crate) fn evaluate(
    sample: &DetectionSample,
    same: &[DetectionHistory],
    top: i32,
    prior: i32,
    callouts: i32,
    cfg: &Config,
    fingerprint: bool,
) -> OfflineScore {
    let mut signals = Vec::new();
    let name = normalize(sample.nickname.as_deref().unwrap_or_default());
    let mut total = group(&name, "name", cfg, &mut signals);
    if total == 0 && name.contains('鱼') {
        bump(
            cfg,
            &mut total,
            &mut signals,
            "name-fish",
            "昵称里有鱼",
            "name",
            8,
        );
    }
    total = total.min(55)
        + group(
            &normalize(sample.signature.as_deref().unwrap_or_default()),
            "sign",
            cfg,
            &mut signals,
        )
        .min(40);
    let level = sample.level.unwrap_or_default();
    if level <= 2 {
        bump(
            cfg,
            &mut total,
            &mut signals,
            "level-low",
            &format!("Lv{level} 新号"),
            "level",
            14,
        );
    } else if level == 3 {
        bump(
            cfg,
            &mut total,
            &mut signals,
            "level-three",
            "Lv3 账号",
            "level",
            6,
        );
    } else if level >= 6 {
        bump(
            cfg,
            &mut total,
            &mut signals,
            "level-high",
            "Lv6 账号",
            "level",
            -10,
        );
    }
    if matches!(sample.verify, Some(0 | 1)) {
        bump(
            cfg,
            &mut total,
            &mut signals,
            "verify",
            "有官方认证",
            "verify",
            -25,
        );
    }
    if sample.vip.is_some_and(|v| v > 0) {
        bump(
            cfg,
            &mut total,
            &mut signals,
            "vip",
            "开通大会员",
            "vip",
            -6,
        );
    }
    if let Some(blue) = sample.avatar_blue {
        if blue >= 0.4 {
            bump(
                cfg,
                &mut total,
                &mut signals,
                "avatar-high",
                "头像大面积鲸鱼蓝",
                "avatar",
                22,
            );
        } else if blue >= 0.25 {
            bump(
                cfg,
                &mut total,
                &mut signals,
                "avatar-medium",
                "头像蓝得可疑",
                "avatar",
                12,
            );
        }
    }
    let nickname = sample.nickname.as_deref().unwrap_or_default();
    let (mut best, mut details) = text_score(&sample.text, nickname, sample.is_reply, cfg);
    let mut text_sum = best.max(0);
    for item in same {
        let (score, clues) = text_score(&item.text, nickname, item.is_reply, cfg);
        text_sum += score.max(0);
        if score > best || details.is_empty() {
            best = score;
            details = clues;
        }
    }
    total += best;
    signals.extend(details);
    for (index, (rule, re)) in cfg.raw.custom.iter().zip(&cfg.custom).enumerate() {
        for comment in std::iter::once(&sample.text).chain(same.iter().map(|s| &s.text)) {
            let normalized = normalize(comment);
            if let Some(hit) = re.find(&normalized).filter(|m| !m.is_empty()) {
                let mut detail = signal(
                    &format!("custom-{}", index + 1),
                    &rule.name,
                    "custom",
                    rule.weight,
                );
                detail.hit = Some(hit.as_str().into());
                detail.pattern = Some(rule.pattern.clone());
                total += rule.weight;
                signals.push(detail);
                break;
            }
        }
    }
    if top >= 3 {
        bump(
            cfg,
            &mut total,
            &mut signals,
            "repeat-page",
            "同页多条一级评论",
            "repeat",
            (5 * (top - 1)).min(15),
        );
    }
    if !same.is_empty() && text_sum - best.max(0) >= 20 {
        bump(
            cfg,
            &mut total,
            &mut signals,
            "repeat-style",
            "同页其他评论亦命中",
            "repeat",
            8,
        );
    }
    if sample.is_up {
        bump(cfg, &mut total, &mut signals, "up", "UP 主本人", "up", -40);
    }
    if callouts > 0 {
        bump(
            cfg,
            &mut total,
            &mut signals,
            "callout",
            "其他用户点名",
            "callout",
            (12 + 4 * (callouts - 1)).min(20),
        );
    }
    let raw = total.clamp(0, 99);
    if fingerprint && best >= 20 {
        total += 8;
        signals.push(signal(
            "fingerprint",
            "跨视频重复或高度相似的评论",
            "history",
            8,
        ));
    }
    if prior >= 2 && !cfg.disabled("prior-pages") {
        bump(
            cfg,
            &mut total,
            &mut signals,
            "prior-pages",
            "其他页面历史记录",
            "history",
            (10 + prior * 6).min(30),
        );
    } else if prior == 1 {
        bump(
            cfg,
            &mut total,
            &mut signals,
            "prior-once",
            "一个页面的历史记录",
            "history",
            10,
        );
    }
    OfflineScore {
        score: total.clamp(0, 99),
        raw,
        text: best,
        signals,
    }
}
pub(crate) fn evidence(
    version: i64,
    text: &str,
    mut offline: OfflineScore,
    cfg: &Config,
) -> Evidence {
    let class = class(offline.score, cfg.raw.threshold);
    offline.signals.sort_by_key(|s| std::cmp::Reverse(s.weight));
    let mut keywords = Vec::new();
    let rules: Vec<_> = offline
        .signals
        .iter()
        .filter(|s| s.weight != 0)
        .map(|s| {
            if let Some(hit) = &s.hit
                && !keywords.contains(hit)
            {
                keywords.push(hit.clone());
            }
            s.label.clone()
        })
        .collect();
    let reason = match class {
        DetectionClass::AiLikely => "Cleaner 判定为大肥鱼",
        DetectionClass::Uncertain => "Cleaner 判定为可疑",
        _ => "Cleaner 未达到可疑阈值",
    };
    let reason = if rules.is_empty() {
        reason.to_owned()
    } else {
        format!("{reason} · {}", rules.join("、"))
    };
    Evidence {
        class,
        rules,
        keywords,
        normalized: normalize(text),
        reason,
        version,
        mode: "cleaner".into(),
        offline,
    }
}
pub(crate) fn index_callout(db: &Connection, rpid: i64, aid: i64, body: &str) -> Result<()> {
    let normalized = normalize(body);
    let capture = REPLY.captures(&normalized);
    let (target, text) = capture
        .as_ref()
        .map(|c| (c.get(1).unwrap().as_str(), c.get(2).unwrap().as_str()))
        .unwrap_or(("", &normalized));
    if CALLOUT.is_match(text) {
        db.execute(
            "INSERT OR IGNORE INTO cleaner_callout_replies VALUES(?1,?2,?3)",
            params![rpid, aid, target],
        )
        .storage()?;
    }
    Ok(())
}
pub(crate) fn seed_callouts(db: &Connection) -> Result<()> {
    if get(db, "cleaner_callouts_indexed")?.is_some() {
        return Ok(());
    }
    let mut query = db
        .prepare("SELECT rpid,aid,body FROM comments WHERE root<>0")
        .storage()?;
    let mut rows = query.query([]).storage()?;
    while let Some(r) = rows.next().storage()? {
        index_callout(
            db,
            r.get(0).storage()?,
            r.get(1).storage()?,
            &r.get::<_, String>(2).storage()?,
        )?;
    }
    put(db, "cleaner_callouts_indexed", 1)
}

fn field(v: &Value, k: &str) -> Option<String> {
    v[k].as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}
fn integer(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str()?.parse().ok())
}
pub(crate) fn sample(v: &Value) -> DetectionSample {
    DetectionSample {
        text: field(v, "text").unwrap_or_default(),
        nickname: field(v, "nickname"),
        signature: field(v, "signature"),
        mid: integer(&v["mid"]),
        comment_id: integer(&v["comment_id"]),
        video: field(v, "video"),
        posted: integer(&v["posted"]),
        history: v["history"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|x| DetectionHistory {
                video: field(x, "video").unwrap_or_default(),
                text: field(x, "text").unwrap_or_default(),
                posted: integer(&x["posted"]),
                is_reply: x["is_reply"].as_bool().unwrap_or(false),
            })
            .collect(),
        level: integer(&v["level"]).map(|v| v as i32),
        verify: integer(&v["verify"]).map(|v| v as i32),
        vip: integer(&v["vip"]).map(|v| v as i32),
        avatar_blue: v["avatar_blue"].as_f64(),
        is_reply: v["is_reply"].as_bool().unwrap_or(false),
        is_up: v["is_up"].as_bool().unwrap_or(false),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    fn fixture() -> Vec<Value> {
        serde_json::from_str(include_str!("../../../tests/fixtures/upstream_parity.json")).unwrap()
    }
    fn compare(row: &Value) {
        let v = &row["sample"];
        let s = sample(v);
        let same: Vec<_> = s
            .history
            .iter()
            .filter(|h| s.video.as_deref() == Some(&h.video))
            .cloned()
            .collect();
        let top = integer(&v["context"]["top_count"]).unwrap_or(
            (same.iter().filter(|h| !h.is_reply).count() + usize::from(!s.is_reply)) as i64,
        );
        let score = evaluate(
            &s,
            &same,
            top as i32,
            integer(&v["context"]["prior_pages"]).unwrap_or(0) as i32,
            integer(&v["context"]["called_out"]).unwrap_or(0) as i32,
            &Config::default_rules(),
            false,
        );
        assert_eq!(
            (score.score as i64, score.raw as i64),
            (row["score"].as_i64().unwrap(), row["raw"].as_i64().unwrap()),
            "{}",
            v["id"]
        );
        let verdict = match class(score.score, 60) {
            DetectionClass::AiLikely => "fish",
            DetectionClass::Uncertain => "suspect",
            _ => "human",
        };
        assert_eq!(row["level"], verdict, "{}", v["id"]);
    }
    #[test]
    fn pinned_upstream_parity() {
        assert_eq!(catalog().len(), 53);
        for row in fixture() {
            compare(&row);
        }
    }
    #[test]
    fn labeled_samples_match_pinned_results() {
        let rows = fixture();
        let by_id: HashMap<_, _> = rows
            .iter()
            .filter_map(|r| Some((r["sample"]["id"].as_str()?, r)))
            .collect();
        for line in include_str!("../../../tests/fixtures/ai_comments.jsonl")
            .lines()
            .filter(|s| !s.trim().is_empty())
        {
            let v: Value = serde_json::from_str(line).unwrap();
            let baseline = by_id[v["id"].as_str().unwrap()];
            assert_eq!(v["text"], baseline["sample"]["text"]);
            let mut row = (*baseline).clone();
            row["sample"] = v;
            compare(&row);
        }
    }
}
