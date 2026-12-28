#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

pub const CAPTURE_CONTROL_FILE: &str = "capture_control.json";
pub const OBSERVED_GEAR_FILE: &str = "observed_gear.json";
pub const OBSERVED_PAGE_FILE: &str = "observed_page.json";
pub const CHARACTER_STORE_FILE: &str = "character_snapshots.json";

pub const DEFAULT_PROFILE_ID: &str = "default";
pub const DEFAULT_PROFILE_NAME: &str = "默认角色";
pub const MAX_DRAFT_LINES: usize = 64;
pub const MAX_DRAFT_CHARS: usize = 3000;
pub const MAX_SECTION_CHARS: usize = 4000;

pub const ALL_SLOT_KEYS: &[&str] = &[
    "头盔",
    "胸甲",
    "手套",
    "裤子",
    "靴子",
    "护符",
    "戒指一",
    "戒指二",
    "双手武器",
    "双手钝击",
    "双手劈砍",
    "远程武器",
    "单手武器一",
    "单手武器二",
    "副手",
];

pub const PAGE_KINDS: &[&str] = &["charms", "skills", "paragon", "warplan", "mercenary"];

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureControl {
    #[serde(default)]
    pub recording_gear: bool,
    #[serde(default)]
    pub page_scan_until_ms: u64,
    #[serde(default)]
    pub scan_page_ticket: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedGearEvent {
    pub seq: u64,
    pub captured_at_ms: u64,
    #[serde(default)]
    pub game_class: Option<String>,
    pub item: EquippedItemSnapshot,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedPageEvent {
    pub seq: u64,
    pub ticket: u64,
    pub captured_at_ms: u64,
    #[serde(default)]
    pub page_kind: Option<String>,
    #[serde(default)]
    pub lines: Vec<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterStore {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default = "default_profile_id")]
    pub active_profile_id: String,
    #[serde(default)]
    pub profiles: Vec<CharacterProfile>,
}

fn default_schema_version() -> u32 {
    1
}

fn default_profile_id() -> String {
    DEFAULT_PROFILE_ID.to_owned()
}

impl Default for CharacterStore {
    fn default() -> Self {
        Self {
            schema_version: 1,
            active_profile_id: DEFAULT_PROFILE_ID.to_owned(),
            profiles: vec![CharacterProfile::default_profile()],
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterProfile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub class_name: String,
    #[serde(default)]
    pub updated_at_ms: u64,
    #[serde(default)]
    pub slots: BTreeMap<String, EquippedItemSnapshot>,
    #[serde(default)]
    pub sections: CharacterSections,
}

impl CharacterProfile {
    pub fn default_profile() -> Self {
        Self {
            id: DEFAULT_PROFILE_ID.to_owned(),
            name: DEFAULT_PROFILE_NAME.to_owned(),
            class_name: String::new(),
            updated_at_ms: now_unix_ms(),
            slots: BTreeMap::new(),
            sections: CharacterSections::default(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterSections {
    #[serde(default)]
    pub charms: String,
    #[serde(default)]
    pub skills: String,
    #[serde(default)]
    pub paragon: String,
    #[serde(default)]
    pub warplan: String,
    #[serde(default)]
    pub mercenary: String,
    #[serde(default)]
    pub notes: String,
}

impl CharacterSections {
    pub fn get(&self, kind: &str) -> Option<&str> {
        match kind {
            "charms" => Some(&self.charms),
            "skills" => Some(&self.skills),
            "paragon" => Some(&self.paragon),
            "warplan" => Some(&self.warplan),
            "mercenary" => Some(&self.mercenary),
            "notes" => Some(&self.notes),
            _ => None,
        }
    }

    pub fn set(&mut self, kind: &str, value: String) -> bool {
        let slot = match kind {
            "charms" => &mut self.charms,
            "skills" => &mut self.skills,
            "paragon" => &mut self.paragon,
            "warplan" => &mut self.warplan,
            "mercenary" => &mut self.mercenary,
            "notes" => &mut self.notes,
            _ => return false,
        };
        *slot = value;
        true
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EquippedItemSnapshot {
    pub slot_key: String,
    #[serde(default)]
    pub item_type: String,
    #[serde(default)]
    pub rarity: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub item_power: Option<u32>,
    #[serde(default)]
    pub quality: Option<u32>,
    #[serde(default)]
    pub is_unique: bool,
    #[serde(default)]
    pub is_mythic: bool,
    #[serde(default)]
    pub is_partial: bool,
    #[serde(default)]
    pub is_locked: bool,
    #[serde(default)]
    pub affixes: Vec<SnapshotAffix>,
    #[serde(default)]
    pub aspect_or_effect: Vec<String>,
    #[serde(default)]
    pub sockets: Vec<String>,
    #[serde(default)]
    pub raw_lines: Vec<String>,
    #[serde(default)]
    pub captured_at_ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotAffix {
    pub name: String,
    #[serde(default)]
    pub raw_text: String,
    #[serde(default)]
    pub value_text: String,
    #[serde(default)]
    pub is_greater: bool,
    #[serde(default)]
    pub is_tempered: bool,
    #[serde(default)]
    pub is_implicit: bool,
    #[serde(default)]
    pub is_low_confidence: bool,
}

const PAGE_ANCHORS: &[(&str, &[&str])] = &[
    ("charms", &["护身符", "赫拉迪姆封印", "护身符套装", "神符插槽"]),
    ("skills", &["技能树", "可用技能点", "技能点数", "技能分配", "技能等级"]),
    ("paragon", &["巅峰盘", "巅峰点数", "雕文等级", "巅峰节点", "传奇节点"]),
    ("warplan", &["战争计划", "活动技能树", "泰瑞尔", "战争计划战术"]),
    (
        "mercenary",
        &["雇佣兵", "援兵", "武器专精", "灵兽恩惠", "亡者之书", "魂灵殿堂", "附魔槽"],
    ),
];

const NOISE_TERMS: &[&str] = &[
    "聊天",
    "密语",
    "好友",
    "队伍频道",
    "世界频道",
    "公会",
    "发送消息",
    "战网",
    "http://",
    "https://",
    "<",
    ">",
    "@",
    "#",
];

fn normalize_spaced_digits(line: &str) -> String {
    let mut out = line.trim().to_owned();
    for label in ["等级", "点数", "剩余"] {
        if let Some(pos) = out.find(label) {
            let split = pos + label.len();
            let (head, tail) = out.split_at(split);
            let trimmed = tail.trim_start();
            if !trimmed.is_empty()
                && trimmed.chars().all(|c| c.is_ascii_digit() || c.is_whitespace())
                && trimmed.chars().filter(|c| c.is_ascii_digit()).count() <= 4
            {
                let digits: String = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
                out = format!("{head} {digits}");
                break;
            }
        }
    }
    out
}

fn is_noise_line(line: &str) -> bool {
    let count = line.chars().count();
    if !(2..=120).contains(&count) {
        return true;
    }
    let lower = line.to_ascii_lowercase();
    if lower.contains("ctrl+shift") {
        return true;
    }
    NOISE_TERMS.iter().any(|term| line.contains(term) || lower.contains(term))
}

fn has_useful_content(line: &str) -> bool {
    line.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
        || (line.contains('/') && line.chars().any(|c| c.is_ascii_digit()))
}

pub fn classify_and_filter_page(raw_lines: &[String]) -> (Option<&'static str>, Vec<String>) {
    let cleaned: Vec<String> = raw_lines
        .iter()
        .map(|s| normalize_spaced_digits(s))
        .filter(|s| !is_noise_line(s))
        .collect();

    let mut best_kind = None;
    let mut best_score = 0usize;
    let mut tied = false;

    for &(kind, anchors) in PAGE_ANCHORS {
        let mut score = 0usize;
        for anchor in anchors {
            let in_header = cleaned.iter().take(4).any(|line| line.contains(anchor));
            let in_body = !in_header && cleaned.iter().skip(4).any(|line| line.contains(anchor));
            if in_header {
                score += 2;
            } else if in_body {
                score += 1;
            }
        }
        if score > best_score {
            best_score = score;
            best_kind = Some(kind);
            tied = false;
        } else if score == best_score && score > 0 {
            tied = true;
        }
    }

    let kind = if best_score > 0 && !tied {
        best_kind
    } else {
        None
    };

    let mut seen = HashSet::new();
    let mut filtered = Vec::new();
    let mut total_chars = 0usize;
    for line in cleaned {
        if filtered.len() >= MAX_DRAFT_LINES {
            break;
        }
        if !has_useful_content(&line) {
            continue;
        }
        let len = line.chars().count();
        if total_chars + len + 1 >= MAX_DRAFT_CHARS {
            break;
        }
        if seen.insert(line.clone()) {
            total_chars += len + 1;
            filtered.push(line);
        }
    }
    (kind, filtered)
}

pub fn merge_section_text(existing: &str, addition: &str) -> Result<String, &'static str> {
    let mut seen = HashSet::new();
    let mut lines = Vec::new();
    for line in existing.lines().chain(addition.lines()) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if seen.insert(trimmed.to_owned()) {
            lines.push(trimmed.to_owned());
        }
    }
    let merged = lines.join("\n");
    if merged.chars().count() > MAX_SECTION_CHARS {
        return Err("合并后超过 4000 字，请精简后再确认");
    }
    Ok(merged)
}

pub fn canonical_slot_key(kind_text: &str, weapon_slot_tag: Option<&str>) -> Option<String> {
    if let Some(tag) = weapon_slot_tag {
        return Some(tag.to_owned());
    }
    for slot in ["头盔", "胸甲", "手套", "裤子", "靴子", "护符"] {
        if kind_text.ends_with(slot) {
            return Some(slot.to_owned());
        }
    }
    if kind_text.ends_with("戒指") {
        return Some("戒指一".to_owned());
    }
    if ["聚能器", "法器", "盾牌", "盾", "图腾"]
        .iter()
        .any(|s| kind_text.ends_with(s))
    {
        return Some("副手".to_owned());
    }
    if ["双手钉锤", "双手锤"].iter().any(|s| kind_text.ends_with(s)) {
        return Some("双手钝击".to_owned());
    }
    if ["双手剑", "双手斧", "双手镰刀", "长柄武器", "剑刃戟"]
        .iter()
        .any(|s| kind_text.ends_with(s))
    {
        return Some("双手劈砍".to_owned());
    }
    if ["法杖", "长杖"].iter().any(|s| kind_text.ends_with(s)) {
        return Some("双手武器".to_owned());
    }
    if ["弓", "弩"].iter().any(|s| kind_text.ends_with(s)) {
        return Some("远程武器".to_owned());
    }
    if ["剑", "斧", "锤", "钉锤", "匕首", "镰刀", "连枷", "魔杖"]
        .iter()
        .any(|s| kind_text.ends_with(s))
    {
        return Some("单手武器一".to_owned());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_classifier_picks_unique_winner_and_strips_noise() {
        let raw = vec![
            "战争计划".into(),
            "泰瑞尔的恩赐".into(),
            "可用点数 1 2".into(),
            "世界频道: 出售装备".into(),
            "https://example.com".into(),
            "x".into(),
            "深坑收益 +20%".into(),
            "深坑收益 +20%".into(),
        ];
        let (kind, lines) = classify_and_filter_page(&raw);
        assert_eq!(kind, Some("warplan"));
        assert_eq!(lines, vec!["战争计划", "泰瑞尔的恩赐", "可用点数 12", "深坑收益 +20%"]);

        let tied = vec!["护身符".into(), "技能树".into()];
        assert_eq!(classify_and_filter_page(&tied).0, None);

        let merc = vec!["雇佣兵".into(), "援兵选择".into(), "拉赫尔".into()];
        assert_eq!(classify_and_filter_page(&merc).0, Some("mercenary"));
    }

    #[test]
    fn merge_section_deduplicates_and_enforces_limit() {
        let merged = merge_section_text("行A\n行B", "行B\n  行C  \n\n").unwrap();
        assert_eq!(merged, "行A\n行B\n行C");
        let huge = "字".repeat(MAX_SECTION_CHARS + 1);
        assert!(merge_section_text(&huge, "新").is_err());
    }

    #[test]
    fn canonical_slot_key_maps_armor_jewelry_and_weapons() {
        assert_eq!(canonical_slot_key("先祖传奇头盔", None).as_deref(), Some("头盔"));
        assert_eq!(canonical_slot_key("先祖暗金戒指", None).as_deref(), Some("戒指一"));
        assert_eq!(canonical_slot_key("先祖传奇双手剑", None).as_deref(), Some("双手劈砍"));
        assert_eq!(canonical_slot_key("先祖传奇双手钉锤", None).as_deref(), Some("双手钝击"));
        assert_eq!(canonical_slot_key("传奇弩", None).as_deref(), Some("远程武器"));
        assert_eq!(canonical_slot_key("传奇法器", None).as_deref(), Some("副手"));
        assert_eq!(canonical_slot_key("传奇匕首", None).as_deref(), Some("单手武器一"));
        assert_eq!(canonical_slot_key("未知文本", None), None);
    }
}
