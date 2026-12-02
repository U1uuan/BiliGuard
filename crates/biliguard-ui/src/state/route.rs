//! Application route enum, sidebar groups with vector icons, and navigation history stack.

use biliguard_contract::{Mid, Rpid};

use crate::icons::Icon;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Route {
    Home,
    Videos,
    Scans,
    Detections,
    Candidates,
    Blacklist,
    Follow,
    ManualWhitelist,
    Protection,
    Rules,
    Debug,
    Login,
    Logs,
    Settings,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteTarget {
    pub route: Route,
    pub detection_mid: Option<Mid>,
    pub debug_rpid: Option<Rpid>,
    pub logs_actions: bool,
    pub scans_completed: bool,
}

impl RouteTarget {
    pub fn simple(route: Route) -> Self {
        Self {
            route,
            detection_mid: None,
            debug_rpid: None,
            logs_actions: false,
            scans_completed: false,
        }
    }

    pub fn detections_for_mid(mid: Mid) -> Self {
        Self {
            route: Route::Detections,
            detection_mid: Some(mid),
            debug_rpid: None,
            logs_actions: false,
            scans_completed: false,
        }
    }

    pub fn debug_comment(rpid: Rpid) -> Self {
        Self {
            route: Route::Debug,
            detection_mid: None,
            debug_rpid: Some(rpid),
            logs_actions: false,
            scans_completed: false,
        }
    }

    pub fn logs_actions() -> Self {
        Self {
            route: Route::Logs,
            detection_mid: None,
            debug_rpid: None,
            logs_actions: true,
            scans_completed: false,
        }
    }
}

pub struct NavGroup {
    pub label: &'static str,
    pub items: &'static [(Route, &'static str, Icon)],
}

pub const NAV_GROUPS: &[NavGroup] = &[
    NavGroup {
        label: "工作台",
        items: &[
            (Route::Home, "概览", Icon::Dashboard),
            (Route::Videos, "视频搜索", Icon::Search),
            (Route::Scans, "扫描任务", Icon::Radar),
            (Route::Detections, "检测结果", Icon::SparkFilter),
        ],
    },
    NavGroup {
        label: "名单管理",
        items: &[
            (Route::Candidates, "黑名单候选", Icon::UserAlert),
            (Route::Blacklist, "已拉黑账号", Icon::Ban),
            (Route::Follow, "关注白名单", Icon::UserCheck),
            (Route::ManualWhitelist, "手动白名单", Icon::UserPlus),
            (Route::Protection, "保护名单", Icon::ShieldCheck),
        ],
    },
    NavGroup {
        label: "系统",
        items: &[
            (Route::Rules, "检测规则", Icon::Sliders),
            (Route::Debug, "规则调试", Icon::Terminal),
            (Route::Login, "B 站账号", Icon::QrCode),
            (Route::Logs, "操作日志", Icon::FileLog),
            (Route::Settings, "系统设置", Icon::Settings),
        ],
    },
];

impl Route {
    pub const ALL: &'static [Route] = &[
        Route::Home,
        Route::Videos,
        Route::Scans,
        Route::Detections,
        Route::Candidates,
        Route::Blacklist,
        Route::Follow,
        Route::ManualWhitelist,
        Route::Protection,
        Route::Rules,
        Route::Debug,
        Route::Login,
        Route::Logs,
        Route::Settings,
    ];

    /// Parses an optional startup route from `BILIGUARD_INITIAL_VIEW` (read-only).
    pub fn from_env_key(key: &str) -> Option<Self> {
        match key.trim().to_ascii_lowercase().as_str() {
            "home" | "overview" => Some(Route::Home),
            "videos" => Some(Route::Videos),
            "scans" => Some(Route::Scans),
            "detections" => Some(Route::Detections),
            "candidates" => Some(Route::Candidates),
            "blacklist" => Some(Route::Blacklist),
            "follow" => Some(Route::Follow),
            "manual_whitelist" | "whitelist" => Some(Route::ManualWhitelist),
            "protection" => Some(Route::Protection),
            "rules" => Some(Route::Rules),
            "debug" => Some(Route::Debug),
            "login" => Some(Route::Login),
            "logs" => Some(Route::Logs),
            "settings" => Some(Route::Settings),
            _ => None,
        }
    }

    pub fn icon(self) -> Icon {
        for group in NAV_GROUPS {
            for &(r, _, icon) in group.items {
                if r == self {
                    return icon;
                }
            }
        }
        Icon::Dashboard
    }

    pub fn title(self) -> &'static str {
        for group in NAV_GROUPS {
            for &(r, title, _) in group.items {
                if r == self {
                    return title;
                }
            }
        }
        "概览"
    }

    pub fn group_label(self) -> &'static str {
        for group in NAV_GROUPS {
            if group.items.iter().any(|&(r, _, _)| r == self) {
                return group.label;
            }
        }
        "工作台"
    }

    pub fn description(self) -> &'static str {
        match self {
            Route::Home => "查看登录、关注同步和评论扫描状态。",
            Route::Videos => "输入关键词、BV 号、AV 号或 B 站视频链接。",
            Route::Scans => "查看扫描进度和已完成记录，暂停后可从已保存的位置继续。",
            Route::Detections => "查看原评论、命中关键词和规则给出的判断理由。",
            Route::Candidates => "已核实拉黑的账号会移出候选，可在「已拉黑账号」查看。",
            Route::Blacklist => "查看当前账号的 B 站黑名单及相关本地检测证据。",
            Route::Follow => "完整关注快照。同步异常时保留最近一次有效名单。",
            Route::ManualWhitelist => "添加你希望始终受到保护的账号。",
            Route::Protection => "管理取消关注冷却期和取消拉黑豁免。",
            Route::Rules => "查看 Cleaner 的原版离线规则，或用同一规则重新筛选历史评论。",
            Route::Debug => "检查单条或批量评论的命中证据，并把人工判断保存为测试样本。",
            Route::Login => "使用哔哩哔哩客户端扫码，授权这个本地工作台访问你的账号。",
            Route::Logs => "查询本地写入记录、关系操作结果及待核验事项。",
            Route::Settings => "调整扫描频率、关注同步与拉黑模式。",
        }
    }

    pub fn is_selectable_list(self) -> bool {
        matches!(
            self,
            Route::Blacklist | Route::Candidates | Route::Protection | Route::Detections
        )
    }

    pub fn is_list_route(self) -> bool {
        matches!(
            self,
            Route::Detections
                | Route::Candidates
                | Route::Blacklist
                | Route::Follow
                | Route::ManualWhitelist
                | Route::Protection
                | Route::Logs
        )
    }
}

/// Browser-like in-app navigation history stack.
#[derive(Clone, Debug)]
pub struct NavHistory {
    entries: Vec<RouteTarget>,
    cursor: usize,
}

impl Default for NavHistory {
    fn default() -> Self {
        Self {
            entries: vec![RouteTarget::simple(Route::Home)],
            cursor: 0,
        }
    }
}

impl NavHistory {
    pub fn current(&self) -> &RouteTarget {
        &self.entries[self.cursor]
    }

    pub fn push(&mut self, target: RouteTarget) {
        if self.entries.get(self.cursor) == Some(&target) {
            return;
        }
        self.entries.truncate(self.cursor + 1);
        self.entries.push(target);
        if self.entries.len() > 64 {
            self.entries.remove(0);
        }
        self.cursor = self.entries.len() - 1;
    }

    pub fn can_go_back(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.cursor + 1 < self.entries.len()
    }

    pub fn go_back(&mut self) -> Option<RouteTarget> {
        if self.can_go_back() {
            self.cursor -= 1;
            Some(self.entries[self.cursor].clone())
        } else {
            None
        }
    }

    pub fn go_forward(&mut self) -> Option<RouteTarget> {
        if self.can_go_forward() {
            self.cursor += 1;
            Some(self.entries[self.cursor].clone())
        } else {
            None
        }
    }
}
