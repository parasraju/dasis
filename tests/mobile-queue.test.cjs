// Runs the shipped inline script without a browser, network, or npm dependencies.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const html = fs.readFileSync(path.join(__dirname, '../src/upload.html'), 'utf8');
const script = html.match(/<script>([\s\S]*?)<\/script>/)[1];

function setup(sendRequest) {
  class Element {
    constructor(tag) { this.tag = tag; this.children = []; this.attrs = {}; this.events = {}; }
    append(...nodes) {
      for (const child of nodes) {
        if (child.parent) child.parent.children = child.parent.children.filter(x => x !== child);
        this.children.push(child);
        child.parent = this;
      }
    }
    replaceChildren() { this.children = []; }
    setAttribute(k, v) { this.attrs[k] = v; }
    removeAttribute(k) { delete this[k]; }
    add(option) { this.append(option); }
    get selectedIndex() { return this.children.findIndex(x => x.value === this.value); }
    focus() {}
    addEventListener(type, fn) { this.events[type] = fn; }
    fire(type) { return this.events[type](); }
  }
  const elements = {};
  const document = {
    createElement: tag => new Element(tag),
    getElementById: id => (elements[id] ??= new Element(id))
  };
  class Option { constructor(label, value) { this.value = value; } }
  class XMLHttpRequest {
    constructor() { this.upload = {}; this.headers = {}; }
    open(method, url) { this.method = method; this.url = url; }
    setRequestHeader(name, value) { this.headers[name] = value; }
    send(file) { sendRequest(this, file); }
  }
  vm.runInNewContext(script, {document, Option, XMLHttpRequest, location: {pathname: '/s/test/'}});
  const picker = elements['upload-picker'], list = elements['upload-queue'], send = elements['upload-send'];
  return { picker, list, send, choose(files) { picker.files = files; picker.fire('change'); } };
}

test('manual submission, stable priority ties, single flight, retry without resending accepted files', async () => {
  const calls = [];
  let active = 0, fail = true;
  const low = {name: 'low.txt', size: 9}, highA = {name: 'first #.txt', size: 1};
  const mid = {name: 'middle.txt', size: 4}, highB = {name: 'next &.txt', size: 5};
  const {list, send, choose} = setup((xhr, file) => {
    assert.equal(++active, 1);
    assert.equal(xhr.method, 'POST');
    assert.equal(xhr.url, '/s/test/upload/' + encodeURIComponent(file.name));
    assert.equal(xhr.headers['Content-Type'], 'application/octet-stream');
    calls.push([file, xhr.headers['X-Dasis-Priority']]);
    setImmediate(() => {
      active--;
      xhr.status = file === highB && fail ? 429 : 201;
      if (xhr.status === 429) fail = false;
      xhr.onload();
    });
  });
  choose([low, highA, mid, highB]);
  const controls = list.children.map(li => li.children[1]);
  for (const [i, value] of [[3, 'high'], [0, 'low'], [1, 'high']]) {
    controls[i].value = value;
    controls[i].fire('change');
  }
  assert.deepEqual(list.children.map(li => li.children[0].children[0].textContent),
    [highA.name, highB.name, mid.name, low.name]);
  assert.equal(calls.length, 0);
  await Promise.all([send.fire('click'), send.fire('click')]);
  assert.deepEqual(calls, [[highA, 'high'], [highB, 'high']]);
  assert.equal(send.textContent, 'Retry remaining');
  assert.equal(controls[1].disabled, true);
  await send.fire('click');
  assert.deepEqual(calls.slice(2), [[highB, 'high'], [mid, 'medium'], [low, 'low']]);
  assert.equal(send.disabled, true);
});

test('oversize batches and files cannot start an upload', () => {
  const {send, choose, list} = setup(() => assert.fail('oversize selection sent'));
  const medium = {name: 'file', size: 1};
  for (const files of [Array(101).fill(medium), [{name: 'large', size: 512 * 1024 ** 2 + 1}],
    Array(5).fill({name: 'many', size: 512 * 1024 ** 2})]) {
    choose(files);
    assert.equal(send.disabled, true);
    assert.equal(list.children.length, 0);
  }
});
