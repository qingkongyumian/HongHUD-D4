const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const test = require('node:test');
const vm = require('node:vm');

function loadPanel() {
  const source = ext => fs.readFileSync(path.join(__dirname, '../../src/desktop/web/panel.' + ext), 'utf8');
  const make = () => ({
    children: [],
    dataset: {},
    value: '',
    checked: false,
    hidden: false,
    disabled: false,
    get firstElementChild() { return this.children[0]; },
    append(...c) { this.children.push(...c); },
    replaceChildren(...c) { this.children = c; },
    contains() { return false; },
    remove() {},
    focus() {},
    setAttribute(k, v) { this[k] = v; },
    removeAttribute(k) { delete this[k]; },
    showModal() { this.open = true; },
    close() { this.open = false; },
  });
  const elements = Object.fromEntries(Array.from(source('html').matchAll(/ id="([^"]+)"/g), m => [m[1], make()]));
  const messages = [];
  const context = {
    overlayStates: {},
    URL,
    Option: function(text, value) { return {text, value}; },
    document: {
      body: {dataset: {}},
      getElementById: id => elements[id],
      createElement: make,
      createElementNS: make,
      querySelectorAll: () => [],
    },
    window: {
      innerWidth: 1280,
      matchMedia: () => ({matches: true, addEventListener() {}}),
      ipc: {postMessage: m => messages.push(JSON.parse(m))},
    },
  };
  vm.runInNewContext(source('js'), context);
  assert.deepEqual(messages.shift(), {ready: true});
  return {context, elements, messages};
}

test('advisor switches workspace in-window (Scheme A), manages drafts, streams progress theater, and resets history on profile switch', () => {
  const {context, elements, messages} = loadPanel();
  context.advisorState({
    activeProfileId: 'p1',
    profiles: [{id: 'p1', name: '主力', slotCount: 1}, {id: 'p2', name: '小号', slotCount: 0}],
    activeProfile: {
      id: 'p1',
      name: '主力',
      slots: {'头盔': {slot_key: '头盔', rarity: '先祖传奇', name: '主宰头', item_power: 900, affixes: [], is_locked: false}},
      sections: {warplan: '已确认行'},
    },
    drafts: {warplan: '战争计划\n深坑 +10%'},
    slotOrder: ['头盔', '胸甲', '戒指一', '戒指二'],
    recordingGear: false,
    pageScanning: false,
    scanRemainingSec: 0,
  });

  assert.equal(elements['advisor-dot'].hidden, true);
  elements['advisor-btn'].onclick();
  assert.equal(context.document.body.dataset.ai, 'open');
  assert.equal(elements['advisor-btn']['aria-pressed'], 'true');
  // Since advisorState was already received, opening the companion must NOT spam a redundant state IPC.
  assert.equal(messages.length, 0);

  // Toggle companion closed and open again
  elements['adv-ai-close'].onclick();
  assert.equal(context.document.body.dataset.ai, 'closed');
  assert.equal(elements['advisor-btn']['aria-pressed'], 'false');
  elements['advisor-btn'].onclick();
  assert.equal(context.document.body.dataset.ai, 'open');

  // In-place 3-lens switch (Actual Gear lens) & contextual 9-Slice inspector
  elements['actual-lens'].onclick();
  assert.equal(elements['reader'].dataset.mode, 'actual');
  assert.equal(elements['adv-actual-stage'].hidden, false);
  elements['advisor-add-slot'].onclick();
  assert.equal(elements['adv-inspector-overlay'].hidden, false);
  elements['adv-insp-close'].onclick();
  assert.equal(elements['adv-inspector-overlay'].hidden, true);

  elements['advisor-record-gear'].onclick();
  assert.deepEqual(messages.pop(), {advisor: 'toggleRecording', on: true});

  elements['advisor-scan-pages'].onclick();
  assert.deepEqual(messages.pop(), {advisor: 'startPageScan'});

  elements['adv-pages-toggle'].onclick();
  assert.equal(elements['adv-pages-drawer'].hidden, false);
  elements['advisor-subtabs'].onclick({target: {closest: () => ({dataset: {kind: 'warplan'}})}});
  assert.equal(elements['advisor-draft-box'].hidden, false);
  elements['advisor-confirm-draft'].onclick();
  assert.deepEqual(messages.pop(), {advisor: 'confirmDraft', kind: 'warplan', text: '战争计划\n深坑 +10%'});

  elements['advisor-detail'].value = 'evidence';
  elements['advisor-focus'].value = 'warplan';
  elements['advisor-question'].value = '下一步点什么？';
  elements['advisor-copy'].onclick();
  const copyMsg = messages.pop();
  assert.equal(copyMsg.advisor, 'copyPrompt');
  assert.equal(copyMsg.detail, 'evidence');
  assert.equal(copyMsg.focus, 'warplan');

  elements['advisor-chatgpt'].onclick();
  const chatMsg = messages.pop();
  assert.equal(chatMsg.advisor, 'openAi');
  assert.equal(chatMsg.target, 'chatgpt');

  context.advisorResult({ok: true, answer: '## 建议\n建议先点深坑节点。', sources: [['d4guides.gg', 'https://d4guides.gg/']]});
  assert.equal(elements['advisor-sources'].hidden, false);
  assert.equal(elements['adv-answer-rich'].hidden, false);
  elements['advisor-codex'].onclick();
  assert.equal(elements['advisor-output'].dataset.busy, 'true');
  assert.match(elements['advisor-output'].textContent, /正在诊断…/);
  assert.equal(elements['adv-theater-live'].hidden, false);
  assert.equal(elements['advisor-codex'].disabled, true);
  assert.equal(elements['advisor-cancel'].hidden, false);
  const firstCodex = messages.pop();
  assert.equal(firstCodex.webSearch, false);
  assert.equal(firstCodex.history.length, 1);
  context.advisorProgress('模型：gpt-6.3-astra');
  assert.match(elements['advisor-output'].textContent, /gpt-6\.3-astra/);
  assert.equal(elements['adv-trace-log'].children.length, 2);
  context.advisorResult({ok: true, answer: '建议先点深坑节点。', sources: []});
  assert.equal(elements['advisor-output'].dataset.busy, 'false');
  assert.equal(elements['advisor-codex'].disabled, false);

  // Switching profile must clear previous conversation history
  context.advisorState({
    activeProfileId: 'p2',
    profiles: [{id: 'p1', name: '主力', slotCount: 1}, {id: 'p2', name: '小号', slotCount: 0}],
    activeProfile: {id: 'p2', name: '小号', slots: {}, sections: {}},
    drafts: {},
    slotOrder: ['头盔'],
    recordingGear: true,
    pageScanning: false,
    scanRemainingSec: 0,
  });
  assert.equal(elements['advisor-dot'].hidden, false);
  elements['adv-speed-web'].onclick();
  assert.equal(elements['advisor-web-search'].checked, true);
  elements['advisor-codex'].onclick();
  const secondCodex = messages.pop();
  assert.equal(secondCodex.webSearch, true);
  assert.equal(secondCodex.history.length, 0);

  // Settings suite: open directly to AI tab, render Windows + WSL agents, select & rescan
  elements['adv-open-settings'].onclick();
  assert.equal(elements['settings'].open, true);
  assert.equal(elements['set-pane-ai'].hidden, false);
  assert.equal(elements['set-pane-display'].hidden, true);
  assert.equal(messages.pop().advisor, 'scanAgents');

  context.advisorAgents({
    wslAvailable: true,
    wslDistros: ['Ubuntu'],
    note: '已检测到 3 个可用 AI Agent。',
    agents: [
      {id: 'wsl:Ubuntu:codex', kind: 'codex', name: 'Codex CLI', environment: 'wsl', distro: 'Ubuntu', commandPath: '/home/dev/.local/bin/codex', version: 'codex-cli 0.180.0', supportsWebSearch: true},
      {id: 'wsl:Ubuntu:claude', kind: 'claude', name: 'Claude Code', environment: 'wsl', distro: 'Ubuntu', commandPath: '/usr/local/bin/claude', version: '2.1.0', supportsWebSearch: false},
      {id: 'win:gemini', kind: 'gemini', name: 'Gemini CLI', environment: 'windows', distro: null, commandPath: 'C:\\npm\\gemini.cmd', version: '1.0.0', supportsWebSearch: false},
    ],
  });
  // Auto + 3 agents + API = 5 cards
  assert.equal(elements['adv-agent-cards'].children.length, 5);
  assert.match(elements['adv-wsl-status'].textContent, /Ubuntu/);
  // Click WSL Codex card to select it
  elements['adv-agent-cards'].children[1].onclick();
  assert.deepEqual(messages.pop(), {advisor: 'selectAgent', agentId: 'wsl:Ubuntu:codex'});
  context.advisorSettings({apiBaseUrl: 'https://api.openai.com/v1/chat/completions', apiModel: 'gpt-5.4', hasApiKey: false, selectedAgentId: 'wsl:Ubuntu:codex'});
  assert.match(elements['adv-engine-label'].textContent, /WSL · Ubuntu · Codex CLI/);
  elements['adv-rescan-agents'].onclick();
  assert.equal(messages.pop().advisor, 'scanAgents');

  // S-Tier #1/#2/#3: deterministic diagnostics, boss banner, enchant odds, and live A/B compare
  context.advisorDiagnostics({
    readinessPercent: 72,
    capturedCount: 9,
    activeSlotCount: 10,
    priorityBoss: {bossName: '瓦尔申', location: '哈维泽 · 恶念地穴', materials: '12× 恶念之心', missingUniques: ['无限法衣']},
    topActions: [{
      slotKey: '戒指一', status: 'needs_enchant', statusLabel: '建议附魔', matchPercent: 74,
      enchantTargetLine: '每秒生命回复', enchantDesiredAffix: '冷却缩减', enchantPoolSize: 53,
      enchantPerRollPct: 3.9, enchantExpectedRolls: 26, recommendedAction: '洗掉生命回复 → 追冷却缩减',
    }],
    slots: [{
      slotKey: '戒指一', status: 'needs_enchant', statusLabel: '建议附魔', matchPercent: 74,
      enchantTargetLine: '每秒生命回复', enchantDesiredAffix: '冷却缩减', enchantPoolSize: 53,
      enchantPerRollPct: 3.9, enchantExpectedRolls: 26, recommendedAction: '洗掉生命回复 → 追冷却缩减',
    }],
  });
  assert.equal(elements['adv-local-diag'].hidden, false);
  assert.equal(elements['adv-boss-banner'].hidden, false);
  assert.equal(elements['adv-top-gaps'].children.length, 1);

  context.advisorCompare({
    slotKey: '戒指一', winner: 'B', headline: '推荐换【新装备 B】（领先 +18.4%）',
    detail: 'A 40 vs B 62', enchantTip: '可洗掉生命回复', candidateLocked: false,
  });
  assert.equal(elements['adv-compare-card'].hidden, false);
  assert.equal(elements['adv-equip-candidate'].disabled, false);
  elements['adv-equip-candidate'].onclick();
  assert.deepEqual(messages.pop(), {advisor: 'equipCandidate'});
  assert.equal(elements['adv-compare-card'].hidden, true);

  // Strict MECE 3+1 Left Rail: Library -> Toolbox (knowledge + boss + enchant + AA) -> Inline Settings close
  elements['nav-library'].onclick();
  assert.equal(context.document.body.dataset.view, 'library');
  elements['nav-tools'].onclick();
  assert.equal(context.document.body.dataset.view, 'tools');
  assert.equal(elements['toolbox-view'].hidden, false);
  const tbMsgs = messages.splice(0);
  assert.ok(tbMsgs.some(m => m.advisor === 'toolboxInit'));
  assert.ok(tbMsgs.some(m => m.advisor === 'enchantPool'));

  context.advisorToolbox({
    knowledge: {
      cards: [{id: 'cube.horadric_basics', domain: 'cube', season: 'S16', verifiedAt: '2026-12-29', title: '赫拉迪姆魔盒', summary: 'S16 魔盒说明', steps: ['第一步'], avoid: '避坑提示'},
              {id: 'crafting.anti_brick_order', domain: 'crafting', season: 'S16', verifiedAt: '2026-12-29', title: '防砖铁律', summary: '先回火再附魔', steps: ['回火'], avoid: '别盲洗'}],
      runes: [{key: 'Rune_Condition_OnMove', nameZh: '跋', action: 'keep', note: '核心必留'},
              {key: 'Rune_Condition_OnEvade', nameZh: '杰姆', action: 'safe', note: '可3合1'}],
    },
    bosses: {bosses: [{name: '瓦尔申', location: '恶念地穴', materials: '12× 恶念之心', ticketSource: '低语宝箱', drops: [{key: 'Chest_Unique_Sorc_002', name: '无限法衣'}]}]},
  });
  assert.equal(elements['tb-enc-rules'].children.length, 1);
  assert.equal(elements['tb-boss-grid'].children.length, 1);
  assert.equal(elements['tb-knowledge-grid'].children.length, 2);
  assert.equal(elements['tb-rune-grid'].children.length, 2);

  context.advisorEnchantPool({poolSize: 53, totalWeight: 1000, affixes: [{key: 'cdr', label: '冷却缩减', weight: 22, perRollPct: 4.5, expectedRolls: 23}]});
  assert.equal(elements['tb-enc-tbody'].children.length, 1);

  elements['tb-aa-next'].onclick();
  assert.equal(elements['tb-aa-kills'].textContent, '1');
  elements['tb-aa-reset'].onclick();
  assert.equal(elements['tb-aa-kills'].textContent, '0');

  // Inline Settings closes back to previous view without modal popup
  elements['settings-btn'].onclick();
  assert.equal(elements['settings'].hidden, false);
  assert.equal(context.document.body.dataset.view, 'settings');
  elements['settings-close'].onclick();
  assert.equal(elements['settings'].hidden, true);
  assert.equal(context.document.body.dataset.view, 'tools');
});
