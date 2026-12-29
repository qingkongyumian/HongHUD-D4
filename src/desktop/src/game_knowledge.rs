use crate::gear_diagnostics::CharacterDiagnosticReport;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::LazyLock;

const KNOWLEDGE_JSON: &str = include_str!("../../../data/game_knowledge.json");
const MAX_CARDS_PER_PROMPT: usize = 5;
const MAX_CONTEXT_CHARS: usize = 2400;

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct KnowledgeDocument {
    version: String,
    season: String,
    verified_at: String,
    source: String,
    #[serde(default)]
    cards: Vec<KnowledgeCard>,
    #[serde(default)]
    runes: Vec<RuneGuidance>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct KnowledgeCard {
    id: String,
    domain: String,
    season: String,
    verified_at: String,
    source: String,
    #[serde(default)]
    aliases: Vec<String>,
    #[serde(default)]
    triggers: Vec<String>,
    title: String,
    human_view: HumanView,
    #[serde(default)]
    ai_facts: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct HumanView {
    summary: String,
    #[serde(default)]
    steps: Vec<String>,
    #[serde(default)]
    avoid: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct RuneGuidance {
    key: String,
    name_zh: String,
    rarity: u8,
    action: String,
    note: String,
}

static KNOWLEDGE: LazyLock<KnowledgeDocument> = LazyLock::new(|| {
    serde_json::from_str(KNOWLEDGE_JSON).unwrap_or(KnowledgeDocument {
        version: "empty".into(),
        season: "S16".into(),
        verified_at: String::new(),
        source: String::new(),
        cards: Vec::new(),
        runes: Vec::new(),
    })
});

pub fn warm_up() {
    let _ = LazyLock::force(&KNOWLEDGE);
}

pub fn ui_payload() -> Value {
    let doc = &*KNOWLEDGE;
    let cards: Vec<Value> = doc
        .cards
        .iter()
        .map(|c| {
            json!({
                "id": c.id,
                "domain": c.domain,
                "season": c.season,
                "verifiedAt": c.verified_at,
                "source": c.source,
                "title": c.title,
                "summary": c.human_view.summary,
                "steps": c.human_view.steps,
                "avoid": c.human_view.avoid,
                "aliases": c.aliases,
            })
        })
        .collect();
    json!({
        "version": doc.version,
        "season": doc.season,
        "verifiedAt": doc.verified_at,
        "cards": cards,
        "runes": doc.runes,
    })
}

pub fn compile_prompt_context(
    question: &str,
    focus: &str,
    diag: Option<&CharacterDiagnosticReport>,
) -> String {
    let doc = &*KNOWLEDGE;
    let q_lower = question.to_lowercase();
    let has_enchant_gap = diag.is_some_and(|d| d.slots.iter().any(|s| s.status == "needs_enchant"));
    let has_unique_gap = diag.is_some_and(|d| {
        d.priority_boss.is_some()
            || d.slots
                .iter()
                .any(|s| s.status == "needs_unique_or_aspect" || s.boss_name.is_some())
    });

    let mut scored: Vec<(i32, &KnowledgeCard)> = Vec::new();
    for card in &doc.cards {
        let mut score = 0i32;

        // Intent / query-driven exact keyword & alias matching
        if !q_lower.is_empty() {
            if q_lower.contains(&card.title.to_lowercase()) {
                score += 12;
            }
            for alias in &card.aliases {
                let a = alias.to_lowercase();
                if !a.is_empty() && q_lower.contains(&a) {
                    score += 8;
                }
            }
            for trig in &card.triggers {
                if let Some(kw) = trig.strip_prefix("kw:") {
                    if !kw.is_empty() && q_lower.contains(&kw.to_lowercase()) {
                        score += 6;
                    }
                }
            }
        }

        // State-driven proactive triggers (does not depend on user mentioning keyword)
        for trig in &card.triggers {
            match trig.as_str() {
                "state:needs_enchant" if has_enchant_gap => score += 4,
                "state:needs_unique" if has_unique_gap => score += 4,
                "focus:warplan" if focus == "warplan" => score += 10,
                _ => {}
            }
        }

        if score > 0 {
            scored.push((score, card));
        }
    }

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));

    let mut out = String::new();
    out.push_str(&format!(
        "【{} 核验规则与证据锚点（{}）】\n",
        doc.season, doc.verified_at
    ));
    out.push_str(
        "证据优先级：客户端预计算数值 > 下方核验规则卡 > 已导入目标攻略 > 联网蓝贴（仅联网模式） > 模型记忆（须标未核实）。\n",
    );
    out.push_str(
        "特别纠偏：暗黑4 S16 为「赫拉迪姆魔盒（Horadric Cube）」，严禁套用暗黑3卡耐魔盒三萃取槽机制。\n",
    );

    let mut count = 0usize;
    for (_, card) in scored {
        if count >= MAX_CARDS_PER_PROMPT {
            break;
        }
        let mut block = format!("- [{}] {}\n", card.id, card.title);
        for fact in &card.ai_facts {
            block.push_str(&format!("  · {fact}\n"));
        }
        if out.chars().count() + block.chars().count() > MAX_CONTEXT_CHARS {
            break;
        }
        out.push_str(&block);
        count += 1;
    }

    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retrieves_horadric_cube_for_kanai_alias() {
        let ctx = compile_prompt_context("卡耐魔盒怎么用？", "full", None);
        assert!(ctx.contains("cube.horadric_basics"));
        assert!(ctx.contains("赫拉迪姆魔盒"));
        assert!(ctx.contains("严禁套用暗黑3"));
    }

    #[test]
    fn retrieves_anti_brick_order_for_enchant_question() {
        let ctx = compile_prompt_context("洗词缀先回火还是先附魔？", "full", None);
        assert!(ctx.contains("crafting.anti_brick_order"));
        assert!(ctx.contains("先回火防砖"));
    }

    #[test]
    fn retrieves_farming_sources_and_respects_budget() {
        let ctx = compile_prompt_context(
            "欧伯度石和门票去哪刷？魔盒洗词缀精造深坑战争计划符文Boss神话暗金全部告诉我",
            "warplan",
            None,
        );
        assert!(ctx.contains("farming.masterwork_obducite"));
        assert!(ctx.contains("farming.boss_materials"));
        assert!(ctx.chars().count() <= MAX_CONTEXT_CHARS + 16);
    }

    #[test]
    fn ui_payload_exposes_cards_and_runes() {
        let val = ui_payload();
        assert!(val["cards"].as_array().is_some_and(|a| a.len() >= 12));
        assert!(val["runes"].as_array().is_some_and(|a| a.len() >= 10));
    }
}
