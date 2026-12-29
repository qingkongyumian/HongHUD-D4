use crate::character_snapshot::{CharacterProfile, EquippedItemSnapshot, ALL_SLOT_KEYS};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

const BOSS_TABLES_JSON: &str = include_str!("../../../data/boss_loot_tables.json");
const ENCHANT_POOLS_JSON: &str = include_str!("../../../data/enchant_pools.json");

#[derive(Debug, Deserialize)]
struct BossLootDocument {
    #[serde(default)]
    bosses: Vec<BossEntry>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct BossEntry {
    #[serde(default)]
    english: String,
    chinese: String,
    #[serde(default)]
    location_chinese: String,
    #[serde(default)]
    materials_chinese: String,
    #[serde(default)]
    ticket_source_chinese: String,
    #[serde(default)]
    items: Vec<String>,
    #[serde(default)]
    item_names_chinese: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct EnchantPoolsDocument {
    #[serde(default)]
    pools: HashMap<String, HashMap<String, EnchantPool>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EnchantPool {
    pool_size: usize,
    total_weight: f64,
    #[serde(default)]
    affixes: Vec<EnchantAffix>,
}

#[derive(Clone, Debug, Deserialize)]
struct EnchantAffix {
    #[allow(dead_code)]
    key: String,
    label: String,
    weight: f64,
}

static BOSS_BY_ITEM: LazyLock<HashMap<String, BossEntry>> = LazyLock::new(|| {
    let mut map = HashMap::new();
    if let Ok(doc) = serde_json::from_str::<BossLootDocument>(BOSS_TABLES_JSON) {
        for boss in doc.bosses {
            for item_key in &boss.items {
                map.entry(item_key.to_ascii_lowercase())
                    .or_insert_with(|| boss.clone());
            }
        }
    }
    map
});

static ENCHANT_POOLS: LazyLock<HashMap<String, HashMap<String, EnchantPool>>> =
    LazyLock::new(|| {
        serde_json::from_str::<EnchantPoolsDocument>(ENCHANT_POOLS_JSON)
            .map(|d| d.pools)
            .unwrap_or_default()
    });

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BossFarmSuggestion {
    pub boss_name: String,
    pub location: String,
    pub materials: String,
    pub missing_uniques: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlotDiagnosticReport {
    pub slot_key: String,
    pub item_type: String,
    pub status: String,
    pub status_label: String,
    pub priority_score: i32,
    pub match_percent: i32,
    pub matched_affix_count: usize,
    pub target_affix_count: usize,
    pub matched_affixes: Vec<String>,
    pub missing_affixes: Vec<String>,
    pub disposable_affixes: Vec<String>,
    pub expected_name: String,
    pub boss_name: Option<String>,
    pub boss_location: Option<String>,
    pub boss_materials: Option<String>,
    pub enchant_target_line: Option<String>,
    pub enchant_desired_affix: Option<String>,
    pub enchant_pool_size: usize,
    pub enchant_per_roll_pct: Option<f64>,
    pub enchant_expected_rolls: Option<u32>,
    pub recommended_action: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterDiagnosticReport {
    pub preset_name: String,
    pub readiness_percent: i32,
    pub captured_count: usize,
    pub active_slot_count: usize,
    pub priority_boss: Option<BossFarmSuggestion>,
    pub worst_gap_slot: Option<String>,
    pub best_enchant_slot: Option<String>,
    pub top_actions: Vec<SlotDiagnosticReport>,
    pub slots: Vec<SlotDiagnosticReport>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemComparisonVerdict {
    pub slot_key: String,
    pub score_a: f64,
    pub score_b: f64,
    pub delta_percent: f64,
    pub winner: String,
    pub headline: String,
    pub detail: String,
    pub enchant_tip: String,
    pub enchant_pool_size: usize,
    pub enchant_per_roll_pct: Option<f64>,
    pub item_a_name: String,
    pub item_b_name: String,
    pub item_a_power: Option<u32>,
    pub item_b_power: Option<u32>,
    pub candidate_locked: bool,
}

fn slot_to_item_type(slot_key: &str) -> &'static str {
    match slot_key {
        "头盔" => "Helm",
        "胸甲" => "ChestArmor",
        "手套" => "Gloves",
        "裤子" => "Legs",
        "靴子" => "Boots",
        "护符" => "Amulet",
        "戒指一" | "戒指二" | "戒指" => "Ring",
        "魔杖" => "Wand",
        "法杖" => "Staff",
        "法器" | "副手" | "聚能器" => "Focus",
        "图腾" => "DruidOffhand",
        "盾牌" | "盾" => "Shield",
        "双手剑" => "Sword2H",
        "双手斧" => "Axe2H",
        "双手锤" | "双手钉锤" => "Mace2H",
        "剑" | "单手武器一" | "单手武器二" => "Sword",
        "斧" => "Axe",
        "锤" | "钉锤" => "Mace",
        "匕首" => "Dagger",
        "弓" | "远程武器" => "Bow",
        "弩" => "Crossbow2H",
        "镰刀" => "Scythe",
        "双手镰刀" => "Scythe2H",
        "长柄武器" => "Polearm",
        "长杖" => "Quarterstaff",
        "连枷" => "Flail",
        "剑刃戟" => "Glaive",
        _ => "Helm",
    }
}

fn slot_to_fixed_id(slot_key: &str) -> Option<&'static str> {
    match slot_key {
        "头盔" => Some("0"),
        "胸甲" => Some("1"),
        "手套" => Some("2"),
        "裤子" => Some("3"),
        "靴子" => Some("4"),
        "护符" => Some("8"),
        "戒指一" => Some("9"),
        "戒指二" => Some("10"),
        _ => None,
    }
}

fn normalize_affix_token(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '+' | '-' | '×' | 'x' | 'X' | '.' | '%' | '(' | ')' | '（' | '）' | ',' | '，' | '[' | ']'))
        .filter(|c| !c.is_ascii_digit())
        .flat_map(char::to_lowercase)
        .collect()
}

fn affix_matches_label(actual_raw: &str, target_label: &str) -> bool {
    let a = normalize_affix_token(actual_raw);
    let t = normalize_affix_token(target_label);
    if a.is_empty() || t.is_empty() {
        return false;
    }
    if a.contains(&t) || t.contains(&a) {
        return true;
    }
    // Common Chinese synonym fallbacks between OCR and client strings
    for (k1, k2) in [
        ("冷却时间缩减", "冷却缩减"),
        ("最大生命值", "生命上限"),
        ("生命最大值", "生命上限"),
        ("核心技能等级", "核心技能"),
        ("法力上限", "最大法力"),
        ("暴击几率", "暴击率"),
    ] {
        if (a.contains(k1) && t.contains(k2)) || (a.contains(k2) && t.contains(k1)) {
            return true;
        }
    }
    false
}

fn is_unique_rarity(rarity: &str) -> bool {
    let lower = rarity.to_ascii_lowercase();
    rarity.contains("暗金") || lower.contains("unique") || lower.contains("mythic")
}

fn lookup_enchant_odds(
    class_name: &str,
    item_type: &str,
    desired_label: &str,
) -> (usize, Option<f64>, Option<u32>) {
    let Some(by_type) = ENCHANT_POOLS.get(class_name) else {
        return (0, None, None);
    };
    let Some(pool) = by_type.get(item_type) else {
        return (0, None, None);
    };
    if pool.pool_size == 0 || pool.total_weight <= 0.0 {
        return (pool.pool_size, None, None);
    }
    let avg_weight = pool.total_weight / pool.pool_size as f64;
    let target_weight = pool
        .affixes
        .iter()
        .find(|a| affix_matches_label(&a.label, desired_label))
        .map(|a| a.weight)
        .unwrap_or(avg_weight);
    // Occultist offers 2 new random candidates drawn from remaining pool (excluding 2 existing lines)
    let denom = (pool.total_weight - 2.0 * avg_weight).max(target_weight.max(1.0));
    let pct = ((2.0 * target_weight / denom) * 100.0).clamp(0.5, 100.0);
    let rounded = (pct * 10.0).round() / 10.0;
    let expected_rolls = (100.0 / rounded.max(0.5)).ceil().clamp(1.0, 999.0) as u32;
    (pool.pool_size, Some(rounded), Some(expected_rolls))
}

struct TargetSlotInfo {
    name: String,
    item_type: String,
    unique_key: Option<String>,
    is_unique: bool,
    labels: Vec<String>,
}

fn collect_target_slots(
    current_build: Option<&Value>,
    variant_index: usize,
) -> (String, String, BTreeMap<String, TargetSlotInfo>) {
    let mut map = BTreeMap::new();
    let Some(build) = current_build.filter(|v| !v.is_null()) else {
        return (String::new(), "未选择目标攻略".to_owned(), map);
    };
    let class_name = build["class"].as_str().unwrap_or("").to_owned();
    let preset_name = build["variants"][variant_index]["name"]
        .as_str()
        .or_else(|| build["title"].as_str())
        .unwrap_or("当前方案")
        .to_owned();
    let variant = &build["variants"][variant_index];
    let src_gear = variant["source"]["gear"].as_object();

    if let Some(gear_arr) = variant["gearAffixes"].as_array() {
        for item in gear_arr {
            let Some(slot) = item["slot"].as_str().filter(|s| !s.trim().is_empty()) else {
                continue;
            };
            let mut unique_key = None;
            let mut is_unique = false;
            let mut item_type = slot_to_item_type(slot).to_owned();

            if let Some(gear_map) = src_gear {
                let src_entry = slot_to_fixed_id(slot)
                    .and_then(|id| gear_map.get(id))
                    .or_else(|| {
                        let name = item["name"].as_str().unwrap_or("");
                        gear_map.values().find(|g| g["name"].as_str() == Some(name) && !name.is_empty())
                    });
                if let Some(se) = src_entry {
                    if let Some(t) = se["itemType"].as_str().filter(|s| !s.is_empty()) {
                        item_type = t.to_owned();
                    }
                    if se["type"].as_str() == Some("uniqueItem") {
                        is_unique = true;
                        unique_key = se["key"].as_str().map(str::to_owned);
                    }
                }
            }

            let labels: Vec<String> = item["labels"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();

            map.insert(
                slot.to_owned(),
                TargetSlotInfo {
                    name: item["name"].as_str().unwrap_or("").to_owned(),
                    item_type,
                    unique_key,
                    is_unique,
                    labels,
                },
            );
        }
    }
    (class_name, preset_name, map)
}

pub fn evaluate_character(
    profile: &CharacterProfile,
    current_build: Option<&Value>,
    variant_index: usize,
) -> CharacterDiagnosticReport {
    let (build_class, preset_name, targets) = collect_target_slots(current_build, variant_index);
    let class_name = if !build_class.is_empty() {
        build_class
    } else {
        profile.class_name.clone()
    };

    let mut ordered_slots: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    for key in ALL_SLOT_KEYS {
        if targets.contains_key(*key) || profile.slots.contains_key(*key) {
            seen.insert((*key).to_owned());
            ordered_slots.push((*key).to_owned());
        }
    }
    for key in targets.keys().chain(profile.slots.keys()) {
        if seen.insert(key.clone()) {
            ordered_slots.push(key.clone());
        }
    }
    if ordered_slots.is_empty() {
        for key in ["头盔", "胸甲", "手套", "裤子", "靴子", "护符", "戒指一", "戒指二"] {
            ordered_slots.push(key.to_owned());
        }
    }

    let mut reports = Vec::new();
    let mut boss_agg: BTreeMap<String, (BossEntry, Vec<String>)> = BTreeMap::new();
    let mut captured_count = 0usize;

    for slot_key in &ordered_slots {
        let equipped = profile.slots.get(slot_key);
        if equipped.is_some() {
            captured_count += 1;
        }
        let target = targets.get(slot_key);
        let item_type = target
            .map(|t| t.item_type.clone())
            .unwrap_or_else(|| slot_to_item_type(slot_key).to_owned());
        let expected_name = target.map(|t| t.name.clone()).unwrap_or_default();

        let boss_hit = target
            .and_then(|t| t.unique_key.as_deref())
            .and_then(|k| BOSS_BY_ITEM.get(&k.to_ascii_lowercase()))
            .cloned();

        let mut matched_affixes = Vec::new();
        let mut missing_affixes = Vec::new();
        let mut disposable_affixes = Vec::new();

        if let (Some(eq), Some(tgt)) = (equipped, target) {
            for label in &tgt.labels {
                let hit = eq
                    .affixes
                    .iter()
                    .any(|a| affix_matches_label(&format!("{} {}", a.name, a.raw_text), label));
                if hit {
                    matched_affixes.push(label.clone());
                } else {
                    missing_affixes.push(label.clone());
                }
            }
            for af in &eq.affixes {
                if af.is_implicit || af.is_tempered {
                    continue;
                }
                let raw = if !af.name.is_empty() {
                    af.name.as_str()
                } else {
                    af.raw_text.as_str()
                };
                let is_wanted = tgt.labels.iter().any(|l| affix_matches_label(raw, l));
                if !is_wanted && !raw.trim().is_empty() {
                    disposable_affixes.push(raw.trim().to_owned());
                }
            }
        }

        let target_count = target.map(|t| t.labels.len()).unwrap_or(0);
        let matched_count = matched_affixes.len();

        let unique_missing_or_low = target.is_some_and(|t| {
            t.is_unique
                && equipped.is_none_or(|eq| {
                    let name_mismatch = !t.name.is_empty()
                        && !eq.name.contains(&t.name)
                        && !t.name.contains(&eq.name);
                    let low_power = eq.item_power.is_some_and(|p| p > 0 && p < 875);
                    name_mismatch || low_power
                })
        });

        let (status, status_label, priority_score, match_percent) = match (equipped, target) {
            (None, Some(_)) => ("missing", "待录入", 90, 0),
            (None, None) => ("missing", "空槽", 15, 0),
            (Some(eq), _) if eq.is_partial => ("critical_gap", "部分采集", 78, 60),
            (Some(eq), Some(_)) if eq.item_power.is_some_and(|p| p > 0 && p < 860) => {
                ("critical_gap", "致命缺口", 95, 58)
            }
            (Some(_), Some(_)) if unique_missing_or_low => {
                ("needs_unique_or_aspect", "缺核心暗金", 88, 66)
            }
            (Some(eq), Some(_))
                if !is_unique_rarity(&eq.rarity)
                    && !missing_affixes.is_empty()
                    && !disposable_affixes.is_empty() =>
            {
                let pct = if target_count > 0 {
                    (52 + (matched_count * 44) / target_count) as i32
                } else {
                    72
                };
                ("needs_enchant", "建议附魔", 74, pct.clamp(45, 92))
            }
            (Some(eq), Some(_)) if target_count > 0 => {
                let pct = (55 + (matched_count * 42) / target_count
                    + usize::from(eq.item_power.is_some_and(|p| p >= 900)) * 3) as i32;
                let clamped = pct.clamp(45, 99);
                if clamped >= 85 {
                    ("solid", "已达标", 12, clamped)
                } else {
                    ("needs_enchant", "待优化", 64, clamped)
                }
            }
            (Some(eq), _) => {
                let pct = if eq.item_power.is_some_and(|p| p >= 900) {
                    94
                } else {
                    84
                };
                ("solid", "已录入", 10, pct)
            }
        };

        // Aggregate boss recommendation for missing / low-IP target uniques
        if unique_missing_or_low {
            if let Some(boss) = boss_hit.as_ref() {
                let label = if !expected_name.is_empty() {
                    expected_name.clone()
                } else {
                    slot_key.clone()
                };
                let entry = boss_agg
                    .entry(boss.chinese.clone())
                    .or_insert_with(|| (boss.clone(), Vec::new()));
                if !entry.1.contains(&label) {
                    entry.1.push(label);
                }
            }
        }

        // S#2 Weighted Occultist Enchant evaluation
        let (enchant_target_line, enchant_desired_affix, enchant_pool_size, enchant_per_roll_pct, enchant_expected_rolls) =
            if status == "needs_enchant" && !missing_affixes.is_empty() && !disposable_affixes.is_empty() {
                let desired = missing_affixes[0].clone();
                let dispose = disposable_affixes[0].clone();
                let (pool_size, pct, rolls) = lookup_enchant_odds(&class_name, &item_type, &desired);
                (Some(dispose), Some(desired), pool_size, pct, rolls)
            } else {
                (None, None, 0, None, None)
            };

        let recommended_action = if let Some(ref dispose) = enchant_target_line {
            let desired = enchant_desired_affix.as_deref().unwrap_or("目标词缀");
            match enchant_per_roll_pct {
                Some(pct) => format!(
                    "去秘术师洗掉「{dispose}」→ 追「{desired}」（池 {enchant_pool_size} 条，单次 ≈ {pct:.1}%）"
                ),
                None => format!("去秘术师洗掉「{dispose}」→ 追「{desired}」"),
            }
        } else if unique_missing_or_low {
            if let Some(ref boss) = boss_hit {
                format!(
                    "刷「{}」（{} / {}）获取「{}」",
                    boss.chinese, boss.location_chinese, boss.materials_chinese, expected_name
                )
            } else if !expected_name.is_empty() {
                format!("优先补齐/升级「{expected_name}」至高物品强度版本")
            } else {
                "优先补齐该部位核心暗金/威能".to_owned()
            }
        } else if status == "critical_gap" {
            "当前物品强度或识别信息不足，建议优先更换 900 底材或补录完整词缀".to_owned()
        } else if status == "missing" {
            "尚未录制，进游戏按 C 悬停该部位即可纳入本地诊断".to_owned()
        } else {
            "当前词缀与攻略契合度良好，可保留或追更高精造暴击".to_owned()
        };

        reports.push(SlotDiagnosticReport {
            slot_key: slot_key.clone(),
            item_type,
            status: status.to_owned(),
            status_label: status_label.to_owned(),
            priority_score,
            match_percent,
            matched_affix_count: matched_count,
            target_affix_count: target_count,
            matched_affixes,
            missing_affixes,
            disposable_affixes,
            expected_name,
            boss_name: boss_hit.as_ref().map(|b| b.chinese.clone()),
            boss_location: boss_hit.as_ref().map(|b| b.location_chinese.clone()),
            boss_materials: boss_hit.as_ref().map(|b| b.materials_chinese.clone()),
            enchant_target_line,
            enchant_desired_affix,
            enchant_pool_size,
            enchant_per_roll_pct,
            enchant_expected_rolls,
            recommended_action,
        });
    }

    let mut ranked = reports.clone();
    ranked.sort_by(|a, b| b.priority_score.cmp(&a.priority_score));

    let readiness_percent = if captured_count == 0 || reports.is_empty() {
        0
    } else {
        let sum: f64 = reports
            .iter()
            .map(|r| match r.status.as_str() {
                "solid" => 100.0,
                "needs_enchant" => 72.0,
                "needs_unique_or_aspect" => 38.0,
                "critical_gap" => 24.0,
                _ => 0.0,
            })
            .sum();
        (sum / reports.len() as f64).round().clamp(0.0, 100.0) as i32
    };

    let priority_boss = boss_agg
        .into_values()
        .max_by_key(|(_, items)| items.len())
        .map(|(boss, items)| BossFarmSuggestion {
            boss_name: boss.chinese,
            location: boss.location_chinese,
            materials: boss.materials_chinese,
            missing_uniques: items,
        });

    let worst_gap_slot = ranked
        .iter()
        .find(|r| r.status != "solid")
        .map(|r| r.slot_key.clone());
    let best_enchant_slot = ranked
        .iter()
        .filter(|r| r.status == "needs_enchant")
        .max_by(|a, b| {
            a.enchant_per_roll_pct
                .unwrap_or(0.0)
                .total_cmp(&b.enchant_per_roll_pct.unwrap_or(0.0))
        })
        .map(|r| r.slot_key.clone());
    let top_actions: Vec<SlotDiagnosticReport> = ranked
        .into_iter()
        .filter(|r| r.status != "solid")
        .take(3)
        .collect();

    CharacterDiagnosticReport {
        preset_name,
        readiness_percent,
        captured_count,
        active_slot_count: reports.len(),
        priority_boss,
        worst_gap_slot,
        best_enchant_slot,
        top_actions,
        slots: reports,
    }
}

impl CharacterDiagnosticReport {
    pub fn format_prompt_summary(&self) -> String {
        let mut out = format!(
            "【本地确定性预诊断（供 AI 参考核对）】\n构筑完成度：{}%（已录入 {}/{} 部位）\n",
            self.readiness_percent, self.captured_count, self.active_slot_count
        );
        if let Some(ref boss) = self.priority_boss {
            out.push_str(&format!(
                "优先巢穴首领：{}（{} · 门票：{}），目标掉落：{}\n",
                boss.boss_name,
                boss.location,
                boss.materials,
                boss.missing_uniques.join("、")
            ));
        }
        for (i, slot) in self.top_actions.iter().enumerate() {
            out.push_str(&format!(
                "Top {} [{}] {}：{}\n",
                i + 1,
                slot.status_label,
                slot.slot_key,
                slot.recommended_action
            ));
        }
        out.push('\n');
        out
    }
}

fn parse_first_number(raw: &str) -> f64 {
    let mut buf = String::new();
    let mut started = false;
    for ch in raw.chars() {
        if ch.is_ascii_digit() || (ch == '.' && started) {
            buf.push(ch);
            started = true;
        } else if ch == ',' && started {
            continue;
        } else if started {
            break;
        }
    }
    buf.parse::<f64>().unwrap_or(0.0)
}

fn score_item(
    item: &EquippedItemSnapshot,
    target: Option<&TargetSlotInfo>,
) -> (f64, usize, usize, Option<String>) {
    let mut score = item
        .item_power
        .map(|p| (p as f64 / 800.0).clamp(0.0, 1.15) * 15.0)
        .unwrap_or(8.0);
    let mut hits = 0usize;
    let mut ga_count = 0usize;
    let mut weakest_non_ga: Option<String> = None;
    let mut weakest_ga: Option<String> = None;

    if let Some(t) = target {
        if t.is_unique && !t.name.is_empty() && item.name.contains(&t.name) {
            score += 28.0;
        }
    }

    for af in &item.affixes {
        let raw = if !af.name.is_empty() {
            af.name.as_str()
        } else {
            af.raw_text.as_str()
        };
        if af.is_greater {
            ga_count += 1;
        }
        let is_hit = target.is_some_and(|t| t.labels.iter().any(|l| affix_matches_label(raw, l)));
        if is_hit {
            hits += 1;
            score += if af.is_greater {
                32.0
            } else if af.is_tempered {
                18.0
            } else {
                22.0
            };
            let val = parse_first_number(&af.value_text);
            if val > 0.0 {
                score += (val + 1.0).log10().min(3.0) * 1.1;
            }
        } else {
            score += if af.is_greater { 4.0 } else { 1.0 };
            if !af.is_tempered && !af.is_implicit && !raw.trim().is_empty() {
                if !af.is_greater && weakest_non_ga.is_none() {
                    weakest_non_ga = Some(raw.trim().to_owned());
                } else if af.is_greater && weakest_ga.is_none() {
                    weakest_ga = Some(raw.trim().to_owned());
                }
            }
        }
    }
    let weakest = weakest_non_ga.or(weakest_ga);
    (score, hits, ga_count, weakest)
}

pub fn compare_items(
    equipped: &EquippedItemSnapshot,
    candidate: &EquippedItemSnapshot,
    current_build: Option<&Value>,
    variant_index: usize,
    profile_class: &str,
) -> ItemComparisonVerdict {
    let (build_class, _, targets) = collect_target_slots(current_build, variant_index);
    let class_name = if !build_class.is_empty() {
        build_class
    } else {
        profile_class.to_owned()
    };
    let slot_key = candidate.slot_key.clone();
    let target = targets.get(&slot_key);
    let item_type = target
        .map(|t| t.item_type.clone())
        .unwrap_or_else(|| slot_to_item_type(&slot_key).to_owned());

    let (sa, hits_a, ga_a, weak_a) = score_item(equipped, target);
    let (sb, hits_b, ga_b, weak_b) = score_item(candidate, target);
    let base_max = sa.max(sb).max(1.0);
    let diff = sb - sa;
    let delta_pct = ((diff.abs() * 100.0) / base_max * 10.0).round() / 10.0;

    let winner = if diff.abs() < 1.5 {
        "Tie"
    } else if diff > 0.0 {
        "B"
    } else {
        "A"
    };
    let pick_b = winner == "B";
    let winner_item = if pick_b { candidate } else { equipped };
    let winner_weak = if pick_b { weak_b } else { weak_a };
    let winner_label = if pick_b { "新装备 B" } else { "当前实穿 A" };

    let headline = match winner {
        "B" => format!("推荐换【新装备 B】（领先 +{delta_pct:.1}%）"),
        "A" => format!("推荐留【当前实穿 A】（领先 +{delta_pct:.1}%）"),
        _ => "两件综合评分非常接近（差距 < 1.5%）".to_owned(),
    };

    let detail = format!(
        "当前 A：{sa:.1} 分（命中 {hits_a} · {ga_a} 太古 · IP {}） vs 新件 B：{sb:.1} 分（命中 {hits_b} · {ga_b} 太古 · IP {}）",
        equipped.item_power.unwrap_or(0),
        candidate.item_power.unwrap_or(0),
    );

    let (enchant_tip, enchant_pool_size, enchant_per_roll_pct) = if is_unique_rarity(&winner_item.rarity) {
        (
            format!("【{winner_label}】为暗金装备（不可附魔），按特效数值与太古择优即可。"),
            0,
            None,
        )
    } else if let Some(dispose) = winner_weak {
        let desired = target
            .and_then(|t| {
                t.labels.iter().find(|l| {
                    !winner_item
                        .affixes
                        .iter()
                        .any(|a| affix_matches_label(&format!("{} {}", a.name, a.raw_text), l))
                })
            })
            .cloned()
            .unwrap_or_default();
        if !desired.is_empty() {
            let (ps, pct, _) = lookup_enchant_odds(&class_name, &item_type, &desired);
            let tip = match pct {
                Some(p) => format!(
                    "建议留【{winner_label}】，洗掉「{dispose}」→ 追「{desired}」（池 {ps} 条 · 单次 ≈ {p:.1}%）"
                ),
                None => format!("建议留【{winner_label}】，洗掉「{dispose}」→ 追「{desired}」"),
            };
            (tip, ps, pct)
        } else {
            (format!("建议留【{winner_label}】，可去秘术师重铸非目标词缀「{dispose}」。"), 0, None)
        }
    } else {
        ("基础词缀已高度契合攻略，可直接回火精造！".to_owned(), 0, None)
    };

    ItemComparisonVerdict {
        slot_key,
        score_a: (sa * 10.0).round() / 10.0,
        score_b: (sb * 10.0).round() / 10.0,
        delta_percent: delta_pct,
        winner: winner.to_owned(),
        headline,
        detail,
        enchant_tip,
        enchant_pool_size,
        enchant_per_roll_pct,
        item_a_name: equipped.name.clone(),
        item_b_name: candidate.name.clone(),
        item_a_power: equipped.item_power,
        item_b_power: candidate.item_power,
        candidate_locked: equipped.is_locked,
    }
}

pub fn warm_up() {
    let _ = LazyLock::force(&BOSS_BY_ITEM);
    let _ = LazyLock::force(&ENCHANT_POOLS);
}

pub fn boss_catalog_json() -> Value {
    let Ok(doc) = serde_json::from_str::<BossLootDocument>(BOSS_TABLES_JSON) else {
        return serde_json::json!({ "bosses": [] });
    };
    let bosses: Vec<Value> = doc
        .bosses
        .into_iter()
        .map(|b| {
            let drops: Vec<Value> = b
                .items
                .iter()
                .map(|k| {
                    let name = b
                        .item_names_chinese
                        .get(k)
                        .cloned()
                        .unwrap_or_else(|| k.clone());
                    serde_json::json!({ "key": k, "name": name })
                })
                .collect();
            serde_json::json!({
                "english": b.english,
                "name": b.chinese,
                "location": b.location_chinese,
                "materials": b.materials_chinese,
                "ticketSource": b.ticket_source_chinese,
                "drops": drops,
            })
        })
        .collect();
    serde_json::json!({ "bosses": bosses })
}

pub fn query_enchant_pool_json(class_name: &str, item_type: &str) -> Value {
    let Some(by_type) = ENCHANT_POOLS.get(class_name) else {
        return serde_json::json!({
            "className": class_name,
            "itemType": item_type,
            "poolSize": 0,
            "totalWeight": 0,
            "affixes": []
        });
    };
    let Some(pool) = by_type.get(item_type) else {
        return serde_json::json!({
            "className": class_name,
            "itemType": item_type,
            "poolSize": 0,
            "totalWeight": 0,
            "affixes": []
        });
    };
    let avg_weight = if pool.pool_size > 0 {
        pool.total_weight / pool.pool_size as f64
    } else {
        0.0
    };
    let mut rows: Vec<Value> = pool
        .affixes
        .iter()
        .map(|a| {
            let denom = (pool.total_weight - 2.0 * avg_weight).max(a.weight.max(1.0));
            let pct = ((2.0 * a.weight / denom) * 100.0).clamp(0.1, 100.0);
            let rounded = (pct * 10.0).round() / 10.0;
            let expected = (100.0 / rounded.max(0.1)).ceil().clamp(1.0, 999.0) as u32;
            serde_json::json!({
                "key": a.key,
                "label": a.label,
                "weight": a.weight,
                "perRollPct": rounded,
                "expectedRolls": expected,
            })
        })
        .collect();
    rows.sort_by(|a, b| {
        let wa = a["weight"].as_f64().unwrap_or(0.0);
        let wb = b["weight"].as_f64().unwrap_or(0.0);
        wb.partial_cmp(&wa).unwrap_or(std::cmp::Ordering::Equal)
    });
    serde_json::json!({
        "className": class_name,
        "itemType": item_type,
        "poolSize": pool.pool_size,
        "totalWeight": pool.total_weight.round(),
        "affixes": rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character_snapshot::SnapshotAffix;
    use serde_json::json;

    #[test]
    fn evaluates_slots_boss_routing_and_weighted_enchant_odds() {
        let mut profile = CharacterProfile::default_profile();
        profile.class_name = "Sorcerer".into();
        profile.slots.insert(
            "戒指一".into(),
            EquippedItemSnapshot {
                slot_key: "戒指一".into(),
                rarity: "先祖传奇".into(),
                name: "毁天灭地指环".into(),
                item_power: Some(900),
                affixes: vec![
                    SnapshotAffix {
                        name: "每秒生命回复".into(),
                        value_text: "+184".into(),
                        ..Default::default()
                    },
                    SnapshotAffix {
                        name: "暴击几率".into(),
                        value_text: "+8.2%".into(),
                        ..Default::default()
                    },
                    SnapshotAffix {
                        name: "暴击伤害".into(),
                        value_text: "+110%".into(),
                        is_tempered: true,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
        );

        let build = json!({
            "class": "Sorcerer",
            "title": "陨石术",
            "variants": [{
                "name": "冲层终局",
                "gearAffixes": [
                    {"slot": "头盔", "name": "星陨冠冕", "labels": ["陨石术"]},
                    {"slot": "戒指一", "name": "毁天灭地", "labels": ["冷却缩减", "暴击几率"]}
                ],
                "source": {
                    "gear": {
                        "0": {"type": "uniqueItem", "key": "Helm_Unique_Sorc_100", "name": "星陨冠冕", "itemType": "Helm"}
                    }
                }
            }]
        });

        let report = evaluate_character(&profile, Some(&build), 0);
        assert_eq!(report.priority_boss.as_ref().map(|b| b.boss_name.as_str()), Some("冰中野兽"));
        let ring = report.slots.iter().find(|s| s.slot_key == "戒指一").expect("ring1");
        assert_eq!(ring.status, "needs_enchant");
        assert_eq!(ring.enchant_target_line.as_deref(), Some("每秒生命回复"));
        assert!(ring.enchant_pool_size > 20, "expected real client pool size, got {}", ring.enchant_pool_size);
        assert!(ring.enchant_per_roll_pct.unwrap_or(0.0) > 0.5);
        assert!(!ring.disposable_affixes.iter().any(|d| d.contains("暴击伤害")));
        assert!(report.format_prompt_summary().contains("冰中野兽"));
    }

    #[test]
    fn compares_equipped_vs_candidate_with_ga_priority() {
        let eq = EquippedItemSnapshot {
            slot_key: "戒指一".into(),
            rarity: "先祖传奇".into(),
            name: "旧戒指".into(),
            item_power: Some(860),
            affixes: vec![SnapshotAffix {
                name: "每秒生命回复".into(),
                value_text: "+180".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let cand = EquippedItemSnapshot {
            slot_key: "戒指一".into(),
            rarity: "先祖传奇".into(),
            name: "新太古戒指".into(),
            item_power: Some(900),
            affixes: vec![
                SnapshotAffix {
                    name: "冷却时间缩减".into(),
                    value_text: "+8.0%".into(),
                    is_greater: true,
                    ..Default::default()
                },
                SnapshotAffix {
                    name: "暴击几率".into(),
                    value_text: "+9.0%".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let build = json!({
            "class": "Sorcerer",
            "variants": [{
                "name": "终局",
                "gearAffixes": [
                    {"slot": "戒指一", "name": "戒指", "labels": ["冷却缩减", "暴击几率"]}
                ]
            }]
        });

        let verdict = compare_items(&eq, &cand, Some(&build), 0, "Sorcerer");
        assert_eq!(verdict.winner, "B");
        assert!(verdict.score_b > verdict.score_a);
        assert!(verdict.headline.contains("新装备 B"));
    }
}
