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
      getElementById: id => elements[id],
      createElement: make,
      createElementNS: make,
      querySelectorAll: () => [],
    },
    window: {
      matchMedia: () => ({matches: true, addEventListener() {}}),
      ipc: {postMessage: m => messages.push(JSON.parse(m))},
    },
  };
  vm.runInNewContext(source('js'), context);
  assert.deepEqual(messages.shift(), {ready: true});
  return {context, elements, messages};
}

test('advisor toggles recording, manages drafts, sends AI actions, and resets history on profile switch', () => {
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
  assert.equal(elements['advisor-dialog'].open, true);
  assert.equal(messages.pop().advisor, 'state');

  elements['advisor-record-gear'].onclick();
  assert.deepEqual(messages.pop(), {advisor: 'toggleRecording', on: true});

  elements['advisor-scan-pages'].onclick();
  assert.deepEqual(messages.pop(), {advisor: 'startPageScan'});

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

  context.advisorResult({ok: true, answer: '建议先点深坑节点。', sources: [['d4guides.gg', 'https://d4guides.gg/']]});
  assert.equal(elements['advisor-sources'].hidden, false);
  elements['advisor-codex'].onclick();
  assert.equal(messages.pop().history.length, 1);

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
  elements['advisor-codex'].onclick();
  assert.equal(messages.pop().history.length, 0);
});
