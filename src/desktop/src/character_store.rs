use crate::atomic_bytes;
use crate::character_snapshot::{
    merge_section_text, now_unix_ms, CaptureControl, CharacterProfile, CharacterSections,
    CharacterStore, EquippedItemSnapshot, ObservedGearEvent, ObservedPageEvent, ALL_SLOT_KEYS,
    CAPTURE_CONTROL_FILE, CHARACTER_STORE_FILE, OBSERVED_GEAR_FILE, OBSERVED_PAGE_FILE,
    PAGE_KINDS,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub struct CharacterStoreManager {
    path: PathBuf,
    pub store: CharacterStore,
    pub drafts: BTreeMap<String, Vec<String>>,
    pub recording_gear: bool,
    pub page_scan_until_ms: u64,
    pub scan_page_ticket: u64,
    pub last_hovered_item: Option<EquippedItemSnapshot>,
    pending_compare_item: Option<EquippedItemSnapshot>,
    last_gear_seq: u64,
    last_page_seq: u64,
    last_scan_error: Option<String>,
    last_scan_message: Option<String>,
}

impl CharacterStoreManager {
    pub fn load(home: &Path) -> Self {
        let path = home.join(CHARACTER_STORE_FILE);
        let mut store = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<CharacterStore>(&bytes).ok())
            .unwrap_or_default();
        if store.profiles.is_empty() {
            store = CharacterStore::default();
        }
        if !store.profiles.iter().any(|p| p.id == store.active_profile_id) {
            store.active_profile_id = store.profiles[0].id.clone();
        }
        Self {
            path,
            store,
            drafts: BTreeMap::new(),
            recording_gear: false,
            page_scan_until_ms: 0,
            scan_page_ticket: 0,
            last_hovered_item: None,
            pending_compare_item: None,
            last_gear_seq: 0,
            last_page_seq: 0,
            last_scan_error: None,
            last_scan_message: None,
        }
    }

    pub fn save(&self) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(&self.store)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        atomic_bytes(&self.path, &bytes)
    }

    pub fn clear_session_files(session: &Path) {
        for name in [CAPTURE_CONTROL_FILE, OBSERVED_GEAR_FILE, OBSERVED_PAGE_FILE] {
            let _ = fs::remove_file(session.join(name));
        }
    }

    pub fn write_control(&self, session: &Path) -> io::Result<()> {
        let control = CaptureControl {
            recording_gear: self.recording_gear,
            page_scan_until_ms: self.page_scan_until_ms,
            scan_page_ticket: self.scan_page_ticket,
        };
        let bytes = serde_json::to_vec(&control)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        atomic_bytes(&session.join(CAPTURE_CONTROL_FILE), &bytes)
    }

    pub fn active_profile(&self) -> &CharacterProfile {
        self.store
            .profiles
            .iter()
            .find(|p| p.id == self.store.active_profile_id)
            .unwrap_or(&self.store.profiles[0])
    }

    fn active_profile_mut(&mut self) -> &mut CharacterProfile {
        let active_id = self.store.active_profile_id.clone();
        if let Some(pos) = self.store.profiles.iter().position(|p| p.id == active_id) {
            &mut self.store.profiles[pos]
        } else {
            &mut self.store.profiles[0]
        }
    }

    pub fn poll_session(&mut self, session: &Path) -> Option<String> {
        let mut note = None;

        if self.page_scan_until_ms > 0 && now_unix_ms() >= self.page_scan_until_ms {
            self.page_scan_until_ms = 0;
            let _ = self.write_control(session);
            note = Some("60 秒角色页自动采集已结束，请核对草稿并逐页确认。".to_owned());
        }

        if let Ok(bytes) = fs::read(session.join(OBSERVED_GEAR_FILE)) {
            if let Ok(event) = serde_json::from_slice::<ObservedGearEvent>(&bytes) {
                if event.seq > self.last_gear_seq {
                    self.last_gear_seq = event.seq;
                    let slot_hint = event.item.slot_key.clone();
                    let name_hint = event.item.name.clone();
                    self.last_hovered_item = Some(event.item.clone());
                    let was_recording = self.recording_gear;
                    if was_recording {
                        if self.ingest_gear(event) {
                            note = Some(format!("已记录实穿装备：{slot_hint} · {name_hint}"));
                        }
                    } else {
                        self.pending_compare_item = Some(event.item);
                    }
                }
            }
        }

        if let Ok(bytes) = fs::read(session.join(OBSERVED_PAGE_FILE)) {
            if let Ok(event) = serde_json::from_slice::<ObservedPageEvent>(&bytes) {
                if event.seq > self.last_page_seq {
                    self.last_page_seq = event.seq;
                    if let Some(err) = event.error {
                        self.last_scan_error = Some(err.clone());
                        note = Some(err);
                    } else if let Some(kind) = event.page_kind.filter(|k| PAGE_KINDS.contains(&k.as_str())) {
                        self.last_scan_error = None;
                        let entry = self.drafts.entry(kind.clone()).or_default();
                        let mut added = 0usize;
                        for line in event.lines {
                            if entry.len() >= 64 {
                                break;
                            }
                            if !entry.contains(&line) {
                                entry.push(line);
                                added += 1;
                            }
                        }
                        let msg = if added > 0 {
                            format!("采集到 {} 草稿 +{added} 行，请在面板核对后确认。", page_label(&kind))
                        } else {
                            format!("{} 页面已扫描（无新增内容）。", page_label(&kind))
                        };
                        self.last_scan_message = Some(msg.clone());
                        note = Some(msg);
                    }
                }
            }
        }

        note
    }

    pub fn take_pending_compare(&mut self) -> Option<EquippedItemSnapshot> {
        self.pending_compare_item.take()
    }

    pub fn equip_candidate(&mut self) -> Result<String, String> {
        let Some(candidate) = self.last_hovered_item.clone() else {
            return Err("没有可替换的候选装备。".into());
        };
        let slot_key = candidate.slot_key.clone();
        if self
            .active_profile()
            .slots
            .get(&slot_key)
            .is_some_and(|cur| cur.is_locked)
        {
            return Err(format!("「{slot_key}」已锁定，请先解锁再替换。"));
        }
        let name = candidate.name.clone();
        self.active_profile_mut().slots.insert(slot_key.clone(), candidate);
        self.save().map_err(|e| format!("保存失败：{e}"))?;
        Ok(format!("已将「{slot_key}」替换为：{name}"))
    }

    pub fn ingest_gear(&mut self, event: ObservedGearEvent) -> bool {
        let mut item = event.item;
        if item.slot_key.is_empty() {
            return false;
        }
        let target_key = resolve_target_slot(self.active_profile(), &item);
        item.slot_key = target_key.clone();

        let profile = self.active_profile_mut();
        if profile.class_name.is_empty() {
            if let Some(class) = event.game_class {
                profile.class_name = class;
            }
        }

        if let Some(existing) = profile.slots.get(&target_key) {
            if existing.is_locked {
                return false;
            }
            if item.is_partial
                && !existing.is_partial
                && existing.name == item.name
                && existing.affixes.len() > item.affixes.len()
            {
                return false;
            }
        }

        item.captured_at_ms = if item.captured_at_ms == 0 {
            event.captured_at_ms
        } else {
            item.captured_at_ms
        };
        profile.slots.insert(target_key, item);
        profile.updated_at_ms = now_unix_ms();
        let _ = self.save();
        true
    }

    pub fn create_profile(&mut self, name: &str, class_name: &str) -> Result<(), String> {
        let clean = name.trim();
        if clean.is_empty() || clean.chars().count() > 40 {
            return Err("角色名称需为 1-40 个字符".into());
        }
        let id = format!("p-{}", now_unix_ms());
        let profile = CharacterProfile {
            id: id.clone(),
            name: clean.to_owned(),
            class_name: class_name.trim().to_owned(),
            updated_at_ms: now_unix_ms(),
            slots: BTreeMap::new(),
            sections: CharacterSections::default(),
        };
        self.store.profiles.push(profile);
        self.store.active_profile_id = id;
        self.drafts.clear();
        self.save().map_err(|e| format!("保存角色失败：{e}"))
    }

    pub fn select_profile(&mut self, id: &str) -> Result<(), String> {
        if !self.store.profiles.iter().any(|p| p.id == id) {
            return Err("角色档案不存在".into());
        }
        self.store.active_profile_id = id.to_owned();
        self.drafts.clear();
        self.save().map_err(|e| format!("切换角色失败：{e}"))
    }

    pub fn rename_profile(&mut self, name: &str) -> Result<(), String> {
        let clean = name.trim();
        if clean.is_empty() || clean.chars().count() > 40 {
            return Err("角色名称需为 1-40 个字符".into());
        }
        let profile = self.active_profile_mut();
        profile.name = clean.to_owned();
        profile.updated_at_ms = now_unix_ms();
        self.save().map_err(|e| format!("重命名失败：{e}"))
    }

    pub fn delete_profile(&mut self, id: &str) -> Result<(), String> {
        if self.store.profiles.len() <= 1 {
            return Err("至少保留一个角色档案，如需重置请点“清空角色”".into());
        }
        let before = self.store.profiles.len();
        self.store.profiles.retain(|p| p.id != id);
        if self.store.profiles.len() == before {
            return Err("角色档案不存在".into());
        }
        if self.store.active_profile_id == id {
            self.store.active_profile_id = self.store.profiles[0].id.clone();
            self.drafts.clear();
        }
        self.save().map_err(|e| format!("删除角色失败：{e}"))
    }

    pub fn clear_active_profile(&mut self) -> Result<(), String> {
        let profile = self.active_profile_mut();
        profile.slots.clear();
        profile.sections = CharacterSections::default();
        profile.updated_at_ms = now_unix_ms();
        self.drafts.clear();
        self.save().map_err(|e| format!("清空失败：{e}"))
    }

    pub fn toggle_lock(&mut self, slot_key: &str) -> Result<(), String> {
        let profile = self.active_profile_mut();
        let Some(item) = profile.slots.get_mut(slot_key) else {
            return Err("该部位尚未采集装备".into());
        };
        item.is_locked = !item.is_locked;
        profile.updated_at_ms = now_unix_ms();
        self.save().map_err(|e| format!("保存锁定状态失败：{e}"))
    }

    pub fn swap_slots(&mut self, left: &str, right: &str) -> Result<(), String> {
        let profile = self.active_profile_mut();
        let mut a = profile.slots.remove(left);
        let mut b = profile.slots.remove(right);
        if let Some(ref mut item) = a {
            item.slot_key = right.to_owned();
            profile.slots.insert(right.to_owned(), item.clone());
        }
        if let Some(ref mut item) = b {
            item.slot_key = left.to_owned();
            profile.slots.insert(left.to_owned(), item.clone());
        }
        profile.updated_at_ms = now_unix_ms();
        self.save().map_err(|e| format!("互换槽位失败：{e}"))
    }

    pub fn delete_slot(&mut self, slot_key: &str) -> Result<(), String> {
        let profile = self.active_profile_mut();
        profile.slots.remove(slot_key);
        profile.updated_at_ms = now_unix_ms();
        self.save().map_err(|e| format!("删除槽位失败：{e}"))
    }

    pub fn upsert_slot(&mut self, mut item: EquippedItemSnapshot) -> Result<(), String> {
        let key = item.slot_key.trim().to_owned();
        if key.is_empty() {
            return Err("部位名称不能为空".into());
        }
        item.slot_key = key.clone();
        if item.captured_at_ms == 0 {
            item.captured_at_ms = now_unix_ms();
        }
        let profile = self.active_profile_mut();
        profile.slots.insert(key, item);
        profile.updated_at_ms = now_unix_ms();
        self.save().map_err(|e| format!("保存装备失败：{e}"))
    }

    pub fn save_section(&mut self, kind: &str, text: &str) -> Result<(), String> {
        if text.chars().count() > 4000 {
            return Err("单页内容不能超过 4000 字".into());
        }
        let profile = self.active_profile_mut();
        if !profile.sections.set(kind, text.to_owned()) {
            return Err("未知的配置页类型".into());
        }
        profile.updated_at_ms = now_unix_ms();
        self.save().map_err(|e| format!("保存配置页失败：{e}"))
    }

    pub fn edit_draft(&mut self, kind: &str, text: &str) {
        if PAGE_KINDS.contains(&kind) {
            let lines: Vec<String> = text
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            if lines.is_empty() {
                self.drafts.remove(kind);
            } else {
                self.drafts.insert(kind.to_owned(), lines);
            }
        }
    }

    pub fn confirm_draft(&mut self, kind: &str, override_text: Option<&str>) -> Result<(), String> {
        if !PAGE_KINDS.contains(&kind) {
            return Err("未知的配置页类型".into());
        }
        let addition = match override_text {
            Some(text) => text.to_owned(),
            None => self.drafts.get(kind).map(|v| v.join("\n")).unwrap_or_default(),
        };
        if addition.trim().is_empty() {
            return Err("草稿为空，没有可确认的内容".into());
        }
        let profile = self.active_profile_mut();
        let existing = profile.sections.get(kind).unwrap_or_default().to_owned();
        let merged = merge_section_text(&existing, &addition).map_err(str::to_owned)?;
        profile.sections.set(kind, merged);
        profile.updated_at_ms = now_unix_ms();
        self.drafts.remove(kind);
        self.save().map_err(|e| format!("确认草稿失败：{e}"))
    }

    pub fn discard_draft(&mut self, kind: &str) {
        self.drafts.remove(kind);
    }

    pub fn ui_state(&self) -> Value {
        let active = self.active_profile();
        let now = now_unix_ms();
        let scan_remaining_sec = self.page_scan_until_ms.saturating_sub(now) / 1000;
        let profiles: Vec<Value> = self
            .store
            .profiles
            .iter()
            .map(|p| {
                json!({
                    "id": p.id,
                    "name": p.name,
                    "className": p.class_name,
                    "slotCount": p.slots.len(),
                })
            })
            .collect();
        let draft_texts: BTreeMap<&String, String> = self
            .drafts
            .iter()
            .map(|(k, v)| (k, v.join("\n")))
            .collect();
        json!({
            "activeProfileId": active.id,
            "profiles": profiles,
            "activeProfile": active,
            "drafts": draft_texts,
            "slotOrder": ALL_SLOT_KEYS,
            "recordingGear": self.recording_gear,
            "pageScanning": scan_remaining_sec > 0,
            "scanRemainingSec": scan_remaining_sec,
            "lastScanError": self.last_scan_error,
            "lastScanMessage": self.last_scan_message,
        })
    }
}

fn page_label(kind: &str) -> &'static str {
    match kind {
        "charms" => "护身符",
        "skills" => "技能",
        "paragon" => "巅峰与雕文",
        "warplan" => "战争计划",
        "mercenary" => "雇佣兵与职业",
        _ => "配置页",
    }
}

fn resolve_target_slot(profile: &CharacterProfile, incoming: &EquippedItemSnapshot) -> String {
    let pair = match incoming.slot_key.as_str() {
        "戒指一" => Some(("戒指一", "戒指二")),
        "单手武器一" => Some(("单手武器一", "单手武器二")),
        _ => None,
    };
    let Some((first, second)) = pair else {
        return incoming.slot_key.clone();
    };
    for slot in [first, second] {
        if let Some(existing) = profile.slots.get(slot) {
            if !existing.name.is_empty()
                && existing.name == incoming.name
                && existing.item_power == incoming.item_power
            {
                return slot.to_owned();
            }
        }
    }
    let first_item = profile.slots.get(first);
    let second_item = profile.slots.get(second);
    if first_item.is_some() && second_item.is_none() {
        second.to_owned()
    } else if first_item.is_some_and(|i| i.is_locked) && second_item.is_none_or(|i| !i.is_locked) {
        second.to_owned()
    } else {
        first.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character_snapshot::SnapshotAffix;

    fn temp_home(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "honghud-charstore-{tag}-{}-{}",
            std::process::id(),
            now_unix_ms()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_item(slot: &str, name: &str, power: u32, partial: bool, affixes: usize) -> EquippedItemSnapshot {
        EquippedItemSnapshot {
            slot_key: slot.into(),
            item_type: format!("先祖传奇{slot}"),
            rarity: "先祖传奇".into(),
            name: name.into(),
            item_power: Some(power),
            is_partial: partial,
            affixes: (0..affixes)
                .map(|i| SnapshotAffix {
                    name: format!("词缀{i}"),
                    value_text: "+10".into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn persists_profiles_respects_locks_and_protects_complete_records() {
        let home = temp_home("locks");
        let mut mgr = CharacterStoreManager::load(&home);
        assert!(mgr.ingest_gear(ObservedGearEvent {
            seq: 1,
            captured_at_ms: 100,
            game_class: Some("Barbarian".into()),
            item: sample_item("头盔", "军帽", 900, false, 4),
        }));
        assert_eq!(mgr.active_profile().class_name, "Barbarian");
        // Partial record of the same item must not overwrite complete record
        assert!(!mgr.ingest_gear(ObservedGearEvent {
            seq: 2,
            captured_at_ms: 200,
            game_class: None,
            item: sample_item("头盔", "军帽", 900, true, 2),
        }));
        assert_eq!(mgr.active_profile().slots["头盔"].affixes.len(), 4);

        // Lock protects against any overwrite
        mgr.toggle_lock("头盔").unwrap();
        assert!(!mgr.ingest_gear(ObservedGearEvent {
            seq: 3,
            captured_at_ms: 300,
            game_class: None,
            item: sample_item("头盔", "新头盔", 925, false, 4),
        }));
        assert_eq!(mgr.active_profile().slots["头盔"].name, "军帽");

        // Reload from disk preserves profile
        let reloaded = CharacterStoreManager::load(&home);
        assert_eq!(reloaded.active_profile().slots["头盔"].name, "军帽");
        assert!(reloaded.active_profile().slots["头盔"].is_locked);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn smart_ring_placement_swap_and_draft_confirm() {
        let home = temp_home("rings");
        let mut mgr = CharacterStoreManager::load(&home);
        mgr.ingest_gear(ObservedGearEvent {
            seq: 1,
            captured_at_ms: 1,
            game_class: None,
            item: sample_item("戒指一", "左戒", 900, false, 3),
        });
        mgr.ingest_gear(ObservedGearEvent {
            seq: 2,
            captured_at_ms: 2,
            game_class: None,
            item: sample_item("戒指一", "右戒", 910, false, 3),
        });
        assert_eq!(mgr.active_profile().slots["戒指一"].name, "左戒");
        assert_eq!(mgr.active_profile().slots["戒指二"].name, "右戒");

        mgr.swap_slots("戒指一", "戒指二").unwrap();
        assert_eq!(mgr.active_profile().slots["戒指一"].name, "右戒");
        assert_eq!(mgr.active_profile().slots["戒指二"].name, "左戒");

        mgr.edit_draft("warplan", "战争计划\n深坑效率 +10%");
        mgr.confirm_draft("warplan", None).unwrap();
        assert!(mgr.drafts.is_empty());
        assert_eq!(mgr.active_profile().sections.warplan, "战争计划\n深坑效率 +10%");
        let _ = fs::remove_dir_all(&home);
    }
}
