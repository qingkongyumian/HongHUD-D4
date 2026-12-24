const assert = require('node:assert/strict');
const test = require('node:test');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

test('browser disables import on return to list and retains exact variant on detail', () => {
  const html = fs.readFileSync(path.join(__dirname,'../../src/desktop/web/d2core_browser.html'),'utf8');
  const elements = Object.fromEntries([...html.matchAll(/ id="([^"]+)"/g)].map(m=>[m[1],{}]));
  const actions = [];
  const ctx = {document:{getElementById:id=>elements[id]},URL,
    window:{ipc:{postMessage:v=>actions.push(v)}}};
  vm.runInNewContext(html.split('<script>')[1].split('</script>')[0],ctx);
  assert.deepEqual(actions,['ready']);
  const link = 'https://www.d2core.com/d4/planner?bd=aB_7&var=3';
  ctx.render(link,true,false);
  assert.equal(elements.start.disabled,false);
  assert.match(elements.status.textContent,/aB_7.*3/);
  elements.start.onclick();
  assert.equal(actions.pop(),'import:'+link);
  ctx.render(null,false,true);
  assert.equal(elements.start.disabled,true);
  assert.equal(elements.start.onclick,null);
  assert.equal(elements.forward.disabled,false);
  assert.equal(elements.back.disabled,true);
});
