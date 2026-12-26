// smt serve: the page. Plain JS, no build step.
//
// Routes live in the hash: #/items, #/items/123?type=1&q=sword, #/monsters/5, #/rooms,
// #/rooms/1, #/rooms/1/14. The list keeps its filters in the query; the detail is the path.
// The map is #/map/1 (map 1 around its best-connected room) or #/map/1/14 (room 1/14 picked).
'use strict';

const TABS = [
  { key: 'characters', label: 'Characters', count: 'characters' },
  { key: 'items', label: 'Items', count: 'items' },
  { key: 'monsters', label: 'Monsters', count: 'monsters' },
  { key: 'rooms', label: 'Rooms', count: 'rooms' },
  { key: 'map', label: 'Map' },
  { key: 'classes', label: 'Classes', count: 'classes' },
  { key: 'races', label: 'Races', count: 'races' },
  { key: 'spells', label: 'Spells', count: 'spells' },
  { key: 'shops', label: 'Shops', count: 'shops' },
  { key: 'gangs', label: 'Gangs', count: 'gangs' },
  { key: 'help', label: 'Help', count: 'help' },
  { key: 'packs', label: 'Packs', count: 'packs' },
];
// Kinds that will get tabs later; shown greyed so the shape of the site is clear.
const LATER = [];
// Kinds with a page of their own, for links.
const PAGES = { item: 'items', monster: 'monsters', class: 'classes', race: 'races', spell: 'spells', shop: 'shops', help: 'help', social: 'help' };
PAGES.gang = 'gangs';
PAGES.character = 'characters';

const $ = (id) => document.getElementById(id);
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) =>
  ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const num = (n) => (n == null ? '' : Number(n).toLocaleString());

let meta = null;
const cache = new Map(); // list URL -> rows
let sort = { key: null, up: false };

async function api(path, opts) {
  const r = await fetch('/api/' + path, opts);
  const body = await r.json().catch(() => ({ error: r.statusText }));
  if (!r.ok) throw new Error(body.error || r.statusText);
  return body;
}

// ------------------------------------------------------------------ routing

function route() {
  const h = location.hash.replace(/^#\/?/, '');
  const [path, qs] = h.split('?');
  const parts = path.split('/').filter(Boolean);
  return { tab: parts[0] || 'items', parts: parts.slice(1), q: new URLSearchParams(qs || '') };
}

function href(tab, parts = [], q) {
  const qs = q && [...q].length ? '?' + q.toString() : '';
  return '#/' + [tab, ...parts].join('/') + qs;
}

function go(tab, parts, q) {
  location.hash = href(tab, parts, q);
}

// ------------------------------------------------------------------ links

function link(v) {
  if (v == null) return '<span class="muted">—</span>';
  if (v.t === 'room') {
    const cls = v.missing ? ' class="missing"' : '';
    return `<a${cls} href="${href('rooms', [v.map, v.room])}">${esc(v.name)}</a> <span class="muted">${v.map}/${v.room}</span>`;
  }
  const page = PAGES[v.t];
  if (v.missing) return `<span class="missing">${esc(v.name)}</span>`;
  if (page) return `<a href="${href(page, [v.id])}">${esc(v.name)}</a>`;
  return `<span class="ref" title="${esc(v.t)} ${v.id}">${esc(v.name)}</span>`;
}

const links = (list) => (list && list.length ? list.map(link).join(', ') : '<span class="muted">none</span>');

function msg(m, label) {
  if (!m) return '';
  if (m.missing) return `<div class="msg">${esc(label)}: <span class="missing">message ${m.number} missing</span></div>`;
  const parts = [['you', m.actor], ['them', m.target], ['room', m.room]].filter(([, t]) => t && t.trim());
  if (!parts.length) return '';
  return `<div class="msg">${esc(label)}: ${parts.map(([w, t]) => `<b>${esc(t)}</b> <span class="muted">(${w})</span>`).join(' · ')}</div>`;
}

const text = (t) => (t && t.text ? `<pre class="desc">${esc(t.text)}</pre>` : '');
const raw = (r) => (r ? `<details class="raw"><summary>Raw record</summary><pre>${esc(JSON.stringify(r, null, 2))}</pre></details>` : '');
// An ANSI screen from the server (lines of runs {t, fg, bg, b}) as a terminal: the colours of
// a DOS console, bold for the bright half.
const screen = (lines) => `<pre class="term">${lines.map((runs) => runs.map((r) =>
  `<span class="f${r.fg}${r.b ? 'b' : ''} k${r.bg}">${esc(r.t)}</span>`).join('')).join('\n')}</pre>`;

const card = (title, body, wide) => (body ? `<div class="card${wide ? ' wide' : ''}"><h2>${esc(title)}</h2>${body}</div>` : '');
const dl = (pairs) => {
  const rows = pairs.filter(([, v]) => v !== null && v !== undefined && v !== '');
  return rows.length ? `<dl>${rows.map(([k, v]) => `<dt>${esc(k)}</dt><dd>${v}</dd>`).join('')}</dl>` : '';
};
const live = '<span class="live" title="As of the last reload">live</span>';
const chips = (xs) => xs.map((x) => `<span class="chip">${x}</span>`).join('');

function abilities(list) {
  if (!list || !list.length) return '';
  // A value of 0 is a flag (Bash 0: it can bash): the name alone says it.
  return chips(list.map((a) => `${esc(a.name)}${a.spell ? ' ' + link(a.spell) : a.value ? ' ' + (a.value > 0 ? '+' : '') + a.value : ''}`));
}

function table(cols, rows) {
  if (!rows.length) return '';
  return `<table><tr>${cols.map((c) => `<th>${esc(c)}</th>`).join('')}</tr>${rows.map((r) => `<tr>${r.map((c) => `<td>${c ?? ''}</td>`).join('')}</tr>`).join('')}</table>`;
}

// ------------------------------------------------------------------ header & tabs

function drawTabs(tab) {
  const c = meta ? meta.counts : {};
  $('tabs').innerHTML =
    TABS.map((t) => {
      // The Map tab goes back to where the map was left.
      const to = t.key === 'map' && MAP.sel ? href('map', MAP.sel.split('/')) : href(t.key);
      const n = t.count ? `<i>${num(c[t.count])}</i>` : '';
      return `<a href="${to}" class="${t.key === tab ? 'on' : ''}">${t.label}${n}</a>`;
    }).join('') +
    LATER.map((l) => `<span title="Not built yet">${l}</span>`).join('');
}

function drawMeta() {
  $('source').textContent = meta.source;
  const b = meta.build;
  const at = new Date((b ? b.built_at : meta.loaded_at) * 1000);
  const warn = $('packwarn');
  warn.hidden = !(b && (b.pack_error || b.new_names));
  if (b && b.pack_error) {
    warn.textContent = 'Packs didn\'t run';
    warn.title = `The world is shown without the packs:\n${b.pack_error}`;
  } else if (b && b.new_names) {
    warn.textContent = 'Pack numbers may differ';
    warn.title = 'The packs name records ids.lock has no number for: start the server once, then reload';
  }
  let rooms = '';
  if (meta.rooms_from.kind === 'set') rooms = ' · rooms from MudPlay set';
  else if (meta.rooms_from.set_error) rooms = ' · rooms from database (set unreadable)';
  const packs = b && b.packs.length ? ` · ${b.packs.length} pack${b.packs.length === 1 ? '' : 's'}` : '';
  $('loaded').textContent = `built ${at.toLocaleTimeString()}${packs}${rooms}`;
  $('loaded').title = meta.rooms_from.kind === 'set'
    ? meta.rooms_from.path
    : meta.rooms_from.set_error || 'No MudPlay set given: rooms are from the database';
}

async function reload() {
  const b = $('reload');
  b.disabled = true;
  b.textContent = 'Rebuilding…';
  try {
    meta = await api('reload', { method: 'POST' });
    cache.clear();
    // the layouts may differ now: lay the map out again, still on the room picked
    MAP.data = null;
    MAP.origin = null;
    MAP.byKey = new Map();
    drawMeta();
    render();
  } catch (e) {
    alert('Reload failed: ' + e.message);
  } finally {
    b.disabled = false;
    b.textContent = 'Reload';
  }
}

// ------------------------------------------------------------------ lists

function options(names, selected, all) {
  return `<option value="">${esc(all)}</option>` + names.map((n, i) => (n ? `<option value="${i}"${String(i) === selected ? ' selected' : ''}>${esc(n)}</option>` : '')).join('');
}

const LISTS = {
  items: {
    url: (q) => 'items?' + new URLSearchParams([...q].filter(([k]) => ['type', 'worn', 'wpn', 'limited', 'lvmin', 'lvmax', 'q'].includes(k))),
    filters: (q) => `
      <input type="search" data-f="q" placeholder="Name…" value="${esc(q.get('q') || '')}">
      <select data-f="type" aria-label="Type">${options(meta.enums.item_types, q.get('type'), 'Any type')}</select>
      ${q.get('type') === '1'
        ? `<select data-f="wpn" aria-label="Weapon type">${options(meta.enums.weapon_types, q.get('wpn'), 'Any weapon type')}</select>`
        : `<select data-f="worn" aria-label="Worn">${options(uniqueWorn(), q.get('worn'), 'Anywhere')}</select>`}
      <label>Level <input type="number" min="0" data-f="lvmin" placeholder="from" value="${esc(q.get('lvmin') || '')}">
        – <input type="number" min="0" data-f="lvmax" placeholder="to" value="${esc(q.get('lvmax') || '')}"></label>
      <label><input type="checkbox" data-f="limited" ${q.get('limited') === '1' ? 'checked' : ''}> limited</label>`,
    cols: (q) => {
      const base = [['id', '#', 'n'], ['name', 'Name'], ['lvl', 'Lvl', 'n', 'lvl_text']];
      if (q.get('type') === '1') return [...base, ['wpn', 'Type'], ['dmg', 'Damage'], ['speed', 'Speed', 'n'], ['weight', 'Wt', 'n'], ['cost_copper', 'Cost', 'n', 'cost']];
      if (q.get('type') === '0') return [...base, ['worn', 'Worn'], ['ac', 'AC', 'n'], ['dr', 'DR', 'n'], ['weight', 'Wt', 'n'], ['cost_copper', 'Cost', 'n', 'cost']];
      return [...base, ['type', 'Type'], ['worn', 'Worn'], ['weight', 'Wt', 'n'], ['cost_copper', 'Cost', 'n', 'cost']];
    },
    key: (r) => [r.id],
  },
  monsters: {
    url: (q) => 'monsters?' + new URLSearchParams([...q].filter(([k]) => ['type', 'align', 'undead', 'lair', 'orphan', 'q'].includes(k))),
    filters: (q) => `
      <input type="search" data-f="q" placeholder="Name…" value="${esc(q.get('q') || '')}">
      <select data-f="type" aria-label="Type">${options(meta.enums.monster_types, q.get('type'), 'Any type')}</select>
      <select data-f="align" aria-label="Alignment">${options(meta.enums.alignments, q.get('align'), 'Any alignment')}</select>
      <label><input type="checkbox" data-f="undead" ${q.get('undead') === '1' ? 'checked' : ''}> undead</label>
      <label><input type="checkbox" data-f="lair" ${q.get('lair') === '1' ? 'checked' : ''}> has lair</label>
      <label title="Built but never put in the game: no room spawns it, no lair makes it, nothing summons it"><input type="checkbox" data-f="orphan" ${q.get('orphan') === '1' ? 'checked' : ''}> orphaned (${num(meta.counts.orphan_monsters)})</label>`,
    cols: () => [['id', '#', 'n'], ['name', 'Name'], ['xp', 'XP', 'n'], ['hp', 'HP', 'n'], ['ac', 'AC', 'n'], ['dr', 'DR', 'n'], ['align', 'Alignment']],
    key: (r) => [r.id],
  },
};

const pct = (n) => (n > 0 ? '+' : '') + n + '%';

LISTS.classes = {
  url: (q) => 'classes?' + new URLSearchParams([...q].filter(([k]) => k === 'q')),
  filters: (q) => `<input type="search" data-f="q" placeholder="Name…" value="${esc(q.get('q') || '')}">`,
  cols: () => [['id', '#', 'n'], ['name', 'Name'], ['magic', 'Magic'], ['weapons', 'Weapons'], ['armour', 'Armour'], ['combat', 'Combat', 'n'], ['exp', 'Exp', 'n', 'exp_pct']],
  key: (r) => [r.id],
  shape: (rows) => rows.map((r) => ({ ...r, exp_pct: pct(r.exp) })),
};

LISTS.races = {
  url: (q) => 'races?' + new URLSearchParams([...q].filter(([k]) => k === 'q')),
  filters: (q) => `<input type="search" data-f="q" placeholder="Name…" value="${esc(q.get('q') || '')}">`,
  cols: () => [['id', '#', 'n'], ['name', 'Name'], ['exp', 'Exp', 'n', 'exp_pct'], ['hp', 'HP/level', 'n'], ['cp', 'CP', 'n']],
  key: (r) => [r.id],
  shape: (rows) => rows.map((r) => ({ ...r, exp_pct: pct(r.exp) })),
};

LISTS.spells = {
  url: (q) => 'spells?' + new URLSearchParams([...q].filter(([k]) => ['school', 'lvmin', 'lvmax', 'q'].includes(k))),
  filters: (q) => `
    <input type="search" data-f="q" placeholder="Name or command…" value="${esc(q.get('q') || '')}">
    <select data-f="school" aria-label="School">${options(['', ...meta.enums.schools.slice(1)], q.get('school'), 'Any school')}
      <option value="orphan"${q.get('school') === 'orphan' ? ' selected' : ''} title="Built but never put in the game: no class learns them and nothing casts them">Orphaned (${num(meta.counts.orphan_spells)})</option></select>
    <label>Level <input type="number" min="0" data-f="lvmin" placeholder="from" value="${esc(q.get('lvmin') || '')}">
      – <input type="number" min="0" data-f="lvmax" placeholder="to" value="${esc(q.get('lvmax') || '')}"></label>`,
  cols: () => [['id', '#', 'n'], ['name', 'Name'], ['cmd', 'Cmd'], ['school', 'School'], ['magelvl', 'Mg', 'n'], ['level', 'Lvl', 'n'], ['mana', 'Mana', 'n'], ['target', 'Target']],
  key: (r) => [r.id],
};

// Shops by zone: the map their rooms are on. Gang shops aren't listed.
LISTS.shops = {
  url: (q) => 'shops?' + new URLSearchParams([...q].filter(([k]) => ['map', 'type', 'q'].includes(k))),
  filters: (q) => `
    <input type="search" data-f="q" placeholder="Name…" value="${esc(q.get('q') || '')}">
    <select data-f="map" aria-label="Zone"><option value="">Any zone</option>${(cache.get('maps') || []).map((m) => `<option value="${m.map}"${String(m.map) === q.get('map') ? ' selected' : ''}>Map ${m.map} · ${esc(m.name || m.common || '')}</option>`).join('')}</select>
    <select data-f="type" aria-label="Type">${options(meta.enums.shop_types.map((t, i) => (i === 11 ? '' : t)), q.get('type'), 'Any type')}</select>`,
  cols: () => [['id', '#', 'n'], ['name', 'Name'], ['type', 'Type'], ['maps', 'Map'], ['room', 'Room'], ['sells', 'Sells', 'n'], ['buys', 'Buys', 'n'], ['markup', 'Markup', 'n', 'markup_pct']],
  key: (r) => [r.id],
  shape: (rows) => rows.map((r) => ({ ...r, markup_pct: r.markup + '%' })),
};

// The characters, by name; the class and race filters take their numbers.
LISTS.characters = {
  url: (q) => 'characters?' + new URLSearchParams([...q].filter(([k]) => ['class', 'race', 'q'].includes(k))),
  filters: (q) => `
    <input type="search" data-f="q" placeholder="Name…" value="${esc(q.get('q') || '')}">
    <select data-f="class" aria-label="Class"><option value="">Any class</option>${(cache.get('classes') || []).map((c) => `<option value="${c.id}"${String(c.id) === q.get('class') ? ' selected' : ''}>${esc(c.name)}</option>`).join('')}</select>
    <select data-f="race" aria-label="Race"><option value="">Any race</option>${(cache.get('races') || []).map((c) => `<option value="${c.id}"${String(c.id) === q.get('race') ? ' selected' : ''}>${esc(c.name)}</option>`).join('')}</select>`,
  cols: () => [['id', '#', 'n'], ['name', 'Name'], ['race', 'Race'], ['class', 'Class'], ['level', 'Lvl', 'n'], ['exp', 'Experience', 'n'], ['room', 'Room'], ['last_on', 'Last on', '', 'last_on_text'], ['gang', 'Gang']],
  key: (r) => [r.id],
  shape: (rows) => rows.map((r) => ({ ...r, last_on_text: when(r.last_on) })),
};

// Unix seconds as a local date and time; 0 is never.
const when = (s) => (s ? new Date(s * 1000).toLocaleString() : 'never');

// Gangs: richest first; the leader links to their character page when there is one.
LISTS.gangs = {
  url: (q) => 'gangs?' + new URLSearchParams([...q].filter(([k]) => k === 'q')),
  filters: (q) => `<input type="search" data-f="q" placeholder="Gang or leader…" value="${esc(q.get('q') || '')}">`,
  cols: () => [['id', '#', 'n'], ['name', 'Name'], ['leader', 'Leader', '', 'leader_cell'], ['members', 'Members', 'n'], ['exp', 'Experience', 'n'], ['founded', 'Founded'], ['flags', 'Flags']],
  key: (r) => [r.id],
  shape: (rows) => rows.map((r) => ({ ...r, leader_cell: r.leader_link || r.leader, flags: chips(r.flags.map(esc)) })),
};

// Help topics (what HELP takes) or, in their own section, the social actions. A search lists the
// topics whose words match first, then those whose text does: `rank` sorts that way.
LISTS.help = {
  url: (q) => 'help?' + new URLSearchParams([...q].filter(([k]) => ['section', 'q'].includes(k))),
  filters: (q) => `
    <input type="search" data-f="q" placeholder="Topic or text…" value="${esc(q.get('q') || '')}">
    <select data-f="section" aria-label="Section">
      <option value="">Help topics</option>
      <option value="socials"${q.get('section') === 'socials' ? ' selected' : ''}>Social actions</option></select>`,
  cols: () => [['name', 'Topic'], ['rank', 'Match', '', 'match'], ['hint', '']],
  key: (r) => [r.id],
  sort: 'rank',
};

// The script packs in the server's scripts folder, read from it as they are now.
LISTS.packs = {
  url: () => 'packs',
  filters: () => (meta.scripts
    ? `<p class="note">Installed in <code>${esc(meta.scripts)}</code></p>` : ''),
  cols: () => [['name', 'Name'], ['version', 'Version'], ['description', 'Description'], ['flags', '']],
  key: (r) => [encodeURIComponent(r.id)],
  shape: (rows) => rows.map((r) => ({ ...r, flags: (r.problem ? `<span class="chip warn" title="${esc(r.problem)}">problem</span>` : '')
    + (r.readme ? '' : '<span class="chip">no README</span>') })),
  empty: () => (meta.scripts ? 'No packs are installed there.'
    : 'smt serve wasn\'t given a scripts folder, so it knows of no packs. Start it with --scripts, or set the scripts folder in smt.toml.'),
};

// The worn locations, each name once (the game's list repeats some), by first code.
function uniqueWorn() {
  const seen = new Set();
  return meta.enums.worn.map((n, i) => (i === 0 || seen.has(n) ? '' : (seen.add(n), n)));
}

async function drawList(tab, r) {
  const el = $('list');
  if (tab === 'rooms') return drawRoomList(r);
  const L = LISTS[tab];
  // the zone filter names the maps
  if (tab === 'shops' && !cache.get('maps')) cache.set('maps', await api('maps'));
  // the character filters name the classes and races
  if (tab === 'characters') {
    if (!cache.get('classes')) cache.set('classes', await api('classes'));
    if (!cache.get('races')) cache.set('races', await api('races'));
  }
  const url = L.url(r.q);
  const fresh = el.dataset.url !== url || el.dataset.tab !== tab;
  if (fresh) {
    el.dataset.url = url;
    el.dataset.tab = tab;
    el.innerHTML = `<div class="filters">${L.filters(r.q)}</div><p class="count" id="count"></p><div id="rows"><p class="empty">Loading…</p></div>`;
    bindFilters(el, tab, r);
  }
  let rows = cache.get(url);
  if (!rows) {
    try {
      rows = await api(url);
    } catch (e) {
      $('rows').innerHTML = `<p class="error">${esc(e.message)}</p>`;
      return;
    }
    cache.set(url, rows);
  }
  if (el.dataset.url !== url) return; // a newer route drew meanwhile
  drawRows(L.cols(r.q), L.shape ? L.shape(rows) : rows, tab, r);
}

function drawRows(cols, rows, tab, r) {
  const sel = r.parts.join('/');
  const s = cols.find((c) => c[0] === sort.key) ? sort : { key: (LISTS[tab] && LISTS[tab].sort) || cols[0][0], up: true };
  const sorted = [...rows].sort((a, b) => {
    const x = a[s.key], y = b[s.key];
    const c = typeof x === 'number' && typeof y === 'number' ? x - y : String(x ?? '').localeCompare(String(y ?? ''), undefined, { numeric: true });
    return s.up ? c : -c;
  });
  $('count').textContent = `${num(rows.length)} ${rows.length === 1 ? 'entry' : 'entries'}`;
  const head = cols.map(([k, label, cls]) => `<th data-k="${k}" class="${cls || ''}${k === s.key ? ' sorted' + (s.up ? ' up' : '') : ''}">${esc(label)}</th>`).join('');
  const body = sorted.map((row) => {
    const key = LISTS[tab] ? LISTS[tab].key(row) : [row.room];
    const parts = tab === 'rooms' ? [r.parts[0], row.room] : key;
    return `<tr data-p="${parts.join('/')}" class="${parts.join('/') === sel ? 'sel' : ''}">${cols.map(([k, , cls, show]) => `<td class="${cls || ''}">${cell(row, k, show)}</td>`).join('')}</tr>`;
  }).join('');
  $('rows').innerHTML = rows.length ? `<table class="rows"><thead><tr>${head}</tr></thead><tbody>${body}</tbody></table>`
    : `<p class="empty">${esc(LISTS[tab] && LISTS[tab].empty ? LISTS[tab].empty() : 'Nothing matches.')}</p>`;
  $('rows').querySelectorAll('th').forEach((th) => th.addEventListener('click', () => {
    sort = { key: th.dataset.k, up: s.key === th.dataset.k ? !s.up : true };
    drawRows(cols, rows, tab, r);
  }));
  $('rows').querySelectorAll('tr[data-p]').forEach((tr) => tr.addEventListener('click', () => {
    go(tab, tr.dataset.p.split('/'), route().q);
  }));
  const on = $('rows').querySelector('tr.sel');
  if (on && !isVisible(on)) on.scrollIntoView({ block: 'center' });
}

function isVisible(el) {
  const a = el.getBoundingClientRect(), b = $('list').getBoundingClientRect();
  return a.top >= b.top && a.bottom <= b.bottom;
}

function cell(row, k, show) {
  const v = row[show || k];
  if (k === 'flags') return v;
  if (v && typeof v === 'object') return link(v);
  if (typeof v === 'number') return num(v);
  return esc(v ?? '');
}

function bindFilters(el, tab, r) {
  el.querySelectorAll('[data-f]').forEach((input) => {
    // each filter its own wait: a change to one doesn't drop another's pending change
    let t;
    const apply = () => {
      const q = new URLSearchParams(route().q);
      const f = input.dataset.f;
      const v = input.type === 'checkbox' ? (input.checked ? '1' : '') : input.value;
      if (tab === 'rooms' && f === 'map') return go('rooms', v ? [v] : []);
      // A new item type: the worn and weapon type filters belong to the old one.
      if (tab === 'items' && f === 'type') { q.delete('worn'); q.delete('wpn'); }
      if (v) q.set(f, v); else q.delete(f);
      go(tab, route().parts, q);
    };
    const typed = input.type === 'search' || input.type === 'number';
    input.addEventListener(typed ? 'input' : 'change', () => {
      clearTimeout(t);
      t = setTimeout(apply, typed ? 300 : 0);
    });
  });
}

async function drawRoomList(r) {
  const el = $('list');
  const map = r.parts[0];
  const q = r.q.get('q') || '';
  const url = map ? `maps/${map}/rooms?q=${encodeURIComponent(q)}` : 'maps';
  const fresh = el.dataset.url !== url || el.dataset.tab !== 'rooms';
  if (!fresh && el.dataset.drawn === '1') {
    el.querySelectorAll('tr[data-p]').forEach((tr) => tr.classList.toggle('sel', tr.dataset.p === r.parts.join('/')));
    return;
  }
  el.dataset.url = url;
  el.dataset.tab = 'rooms';
  el.dataset.drawn = '';
  let maps = cache.get('maps');
  if (!maps) cache.set('maps', (maps = await api('maps')));
  const note = meta.rooms_from.kind === 'set'
    ? 'Rooms from the MudPlay set. Mods’ rooms are hidden.'
    : 'Rooms from the database.';
  el.innerHTML = `<div class="filters">
      <select data-f="map" aria-label="Map"><option value="">Pick a map…</option>${maps.map((m) => `<option value="${m.map}"${String(m.map) === map ? ' selected' : ''}>Map ${m.map} · ${esc(m.name || m.common || '')} (${num(m.rooms)})</option>`).join('')}</select>
      ${map ? `<input type="search" data-f="q" placeholder="Room name or number…" value="${esc(q)}">` : ''}
    </div><p class="note">${note}</p><p class="count" id="count"></p><div id="rows"></div>`;
  bindFilters(el, 'rooms', r);
  if (!map) {
    $('count').textContent = `${maps.length} maps`;
    $('rows').innerHTML = `<table class="rows"><thead><tr><th class="n">Map</th><th class="n">Rooms</th><th>Name, or its most common room name</th></tr></thead><tbody>${maps.map((m) => `<tr data-m="${m.map}"><td class="n">${m.map}</td><td class="n">${num(m.rooms)}</td><td>${esc(m.name || m.common || '')}</td></tr>`).join('')}</tbody></table>`;
    $('rows').querySelectorAll('tr[data-m]').forEach((tr) => tr.addEventListener('click', () => go('rooms', [tr.dataset.m])));
    el.dataset.drawn = '1';
    return;
  }
  let rows = cache.get(url);
  if (!rows) {
    try { rows = await api(url); } catch (e) { $('rows').innerHTML = `<p class="error">${esc(e.message)}</p>`; return; }
    cache.set(url, rows);
  }
  rows = rows.map((x) => ({ ...x, flags: [x.lair && 'lair', x.shop && 'shop', x.npc && 'NPC'].filter(Boolean).map((f) => `<span class="chip">${f}</span>`).join('') }));
  drawRows([['room', 'Room', 'n'], ['name', 'Name'], ['flags', '']], rows, 'rooms', r);
  el.dataset.drawn = '1';
}

// ------------------------------------------------------------------ details

async function drawDetail(tab, r) {
  const el = $('detail');
  const main = $('main');
  const want = tab === 'rooms' ? r.parts.length === 2 : r.parts.length === 1;
  main.classList.toggle('has-detail', want);
  if (!want) {
    el.innerHTML = `<p class="empty">${tab === 'rooms' ? 'Pick a map, then a room. Or type map/room, like 1/14, in the jump box.' : 'Pick an entry from the list.'}</p>`;
    return;
  }
  const path = tab === 'rooms' ? `rooms/${r.parts[0]}/${r.parts[1]}` : `${tab}/${r.parts[0]}`;
  el.dataset.path = path;
  let v;
  try {
    v = await api(path);
  } catch (e) {
    el.innerHTML = `<p class="error">${esc(e.message)}</p>`;
    return;
  }
  if (el.dataset.path !== path) return;
  const back = `<a class="back" href="${href(tab, tab === 'rooms' ? [r.parts[0]] : [], r.q)}">← Back to the list</a>`;
  el.innerHTML = back + DETAILS[tab](v);
  if (tab === 'classes') bindClassExp(v);
  el.scrollTop = 0;
  if (tab === 'characters' && meta.edit) EDIT.draw(v);
  if (tab === 'packs') PACKS.draw(v);
}

// ------------------------------------------------------------------ editing (smt serve --edit)

// A character's coins, bank balances, level and new items. The forms are filled from the game's own
// database, not the page's snapshot, and say which one that is. The server's lock is what
// keeps a change out of a running world; the warning is there whether or not it's running.
const EDIT = {
  COINS: ['copper', 'silver', 'gold', 'platinum', 'runic'],
  MOST: 4294967295,
  said: '',

  async draw(v) {
    const main = $('detail').querySelector('.cards');
    const el = document.createElement('section');
    el.className = 'edit';
    el.setAttribute('aria-label', 'Edit');
    main.before(el);
    let f;
    try {
      f = await api(`edit/characters/${v.id}`);
    } catch (e) {
      el.innerHTML = `<p class="error">Can't edit: ${esc(e.message)}</p>`;
      return;
    }
    const field = (name, label, value) =>
      `<label>${label} <input type="number" name="${esc(name)}" min="0" max="${this.MOST}" step="1" required value="${value}"></label>`;
    el.innerHTML = `
      <p class="warning" role="note"><b>You can't make edits to a server that is running.</b> Stop it first.
        Changes go to <code>${esc(f.database)}</code>, and there's no undo.</p>
      <p class="said" role="status">${esc(this.said)}</p>
      <div class="forms">
        <form data-form="money"><h3>Money</h3>
          <fieldset><legend>Carried</legend>${this.COINS.map((c) => field(c, c, f.money.coins[c])).join('')}</fieldset>
          <fieldset><legend>In the bank, in copper</legend>
            ${f.money.books.map((b, i) => field(`bank${i}`, esc(f.banks[i].name), b.balance)).join('')
              || '<span class="muted">No bank books. A first deposit in the game opens one.</span>'}
            ${f.money.books.length ? '<p class="muted">A gold crown is 100, a platinum piece 10,000 and a runic coin 1,000,000.</p>' : ''}
          </fieldset>
          <button>Save the money</button></form>
        <form data-form="level"><h3>Level</h3>
          ${f.levels
            ? `<label>Level <input type="number" name="level" min="1" max="${f.levels.length}" step="1" required value="${f.standing.level}"></label>
               <p class="muted" data-means></p><button>Set the level</button>`
            : '<p class="muted">The world has no such class or race, so it can\'t say what a level needs.</p>'}</form>
        <form data-form="give"><h3>Give an item</h3>
          <label>Item <input type="search" name="q" placeholder="Name or number…" autocomplete="off"></label>
          <div class="found"></div>
          <label>How many <input type="number" name="count" min="1" max="100" step="1" value="1" required></label>
          <button disabled>Give it</button></form>
      </div>`;
    this.said = '';
    this.money(el.querySelector('[data-form=money]'), v, f);
    if (f.levels) this.level(el.querySelector('[data-form=level]'), v, f);
    this.give(el.querySelector('[data-form=give]'), v);
  },

  // Sends a change; the page is drawn again when it was made.
  async send(form, path, body) {
    const say = form.closest('.edit').querySelector('.said');
    const buttons = form.closest('.edit').querySelectorAll('button');
    say.className = 'said';
    say.textContent = 'Saving…';
    buttons.forEach((b) => { b.disabled = true; });
    try {
      const r = await api(path, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
      this.said = r.done + (r.stale ? ` It's in the database, but this page couldn't be brought up to date: ${r.stale}` : '');
      cache.clear();
      meta = await api('meta');
      drawMeta();
      render();
    } catch (e) {
      say.className = 'said error';
      say.textContent = e.message;
      buttons.forEach((b) => { b.disabled = false; });
    }
  },

  money(form, v, f) {
    form.addEventListener('submit', (ev) => {
      ev.preventDefault();
      const was = f.money;
      const n = (k) => Number(form.elements[k].value);
      const now = {
        coins: Object.fromEntries(this.COINS.map((c) => [c, n(c)])),
        books: was.books.map((b, i) => ({ bank: b.bank, balance: n(`bank${i}`) })),
      };
      const changes = [
        ...this.COINS.filter((c) => now.coins[c] !== was.coins[c]).map((c) => `${c}: ${num(was.coins[c])} to ${num(now.coins[c])}`),
        ...was.books.flatMap((b, i) => (now.books[i].balance !== b.balance
          ? [`${f.banks[i].name}: ${num(b.balance)} to ${num(now.books[i].balance)} copper`] : [])),
      ];
      if (!changes.length) {
        form.closest('.edit').querySelector('.said').textContent = 'Nothing to save: no number is different.';
        return;
      }
      if (!confirm(`Change ${v.name}'s money in ${f.database}?\n\n${changes.join('\n')}`)) return;
      this.send(form, `edit/characters/${v.id}/money`, { was, now });
    });
  },

  level(form, v, f) {
    const { level: was, exp } = f.standing;
    const input = form.elements.level;
    const means = form.querySelector('[data-means]');
    // what the level chosen comes to; the same words are in the question asked before saving
    const says = () => {
      const now = Number(input.value);
      const need = f.levels[now - 1];
      if (need === undefined || now === was) return `${num(exp)} experience now.`;
      return now > was
        ? `Experience ${exp >= need ? `stays ${num(exp)}` : `${num(exp)} to ${num(need)}`}. The character points and lives of ${now - was === 1 ? 'the level' : `the ${now - was} levels`} are added, as training gives them. Hit points are rolled again at the next login. Kai powers and spells aren't given.`
        : `Experience ${num(exp)} to ${num(need)}. At the next login the game resets the stats, hands the points back to spend again, ends spells in effect and moves the character to the reincarnation room.`;
    };
    const draw = () => { means.textContent = says(); };
    input.addEventListener('input', draw);
    draw();
    form.addEventListener('submit', (ev) => {
      ev.preventDefault();
      const now = Number(input.value);
      if (now === was) {
        form.closest('.edit').querySelector('.said').textContent = `Nothing to save: ${v.name} is level ${was}.`;
        return;
      }
      if (!confirm(`Change ${v.name} from level ${was} to ${now} in ${f.database}?\n\n${says()}`)) return;
      this.send(form, `edit/characters/${v.id}/level`, { was, now });
    });
  },

  give(form, v) {
    const found = form.querySelector('.found');
    const button = form.querySelector('button');
    let asked = 0;
    form.elements.q.addEventListener('input', async () => {
      const q = form.elements.q.value.trim();
      const mine = ++asked;
      button.disabled = true;
      if (!q) { found.innerHTML = ''; return; }
      const rows = /^\d+$/.test(q)
        ? await api(`items/${q}`).then((i) => [{ id: i.id, name: i.name }], () => [])
        : await api('items?' + new URLSearchParams({ q })).catch(() => []);
      if (mine !== asked) return;
      found.innerHTML = rows.slice(0, 12).map((r) => `<label><input type="radio" name="item" value="${r.id}"> ${esc(r.name)}
          <span class="muted">#${r.id}${r.type ? ` · ${esc(r.type)}` : ''}${r.dmg ? ` · ${esc(r.dmg)}` : ''}${r.limit ? ` · limited to ${num(r.limit)}` : ''}</span></label>`).join('')
        + (rows.length > 12 ? `<p class="muted">and ${num(rows.length - 12)} more: type more of the name</p>` : '')
        || '<p class="muted">Nothing matches.</p>';
    });
    found.addEventListener('change', () => { button.disabled = !form.elements.item; });
    form.addEventListener('submit', (ev) => {
      ev.preventDefault();
      const item = Number(new FormData(form).get('item'));
      if (item) this.send(form, `edit/characters/${v.id}/give`, { item, count: Number(form.elements.count.value) });
    });
  },
};

// ------------------------------------------------------------------ packs

// A pack's pack.toml: shown, and with --edit a form. What's typed is kept by pack while other
// pages are looked at, with the text it was typed over: a file changed meanwhile is refused.
const PACKS = {
  drafts: new Map(),
  said: null, // {id, html}: what the last save came to, shown once the page is drawn again

  body(v) {
    const { path, text: t } = v.manifest;
    const where = `<p class="note"><code>${esc(path)}</code></p>`;
    if (t == null) return `${where}<p class="error">${esc(v.problem || 'It can\'t be read.')}</p>`;
    if (!meta.edit) return `${where}<pre class="manifest" tabindex="0">${esc(t)}</pre>`;
    return `${where}<form autocomplete="off">
      <textarea name="toml" class="manifest" aria-label="pack.toml" spellcheck="false" wrap="off" rows="${Math.min(30, Math.max(8, t.split('\n').length + 1))}"></textarea>
      <p class="note">The game server reads it when it next starts. The pack then counts as edited since it was
        installed: <code>silvermere scripts update</code> warns, and puts the published file back.</p>
      <div class="said" role="status"></div>
      <div class="save"><button>Save pack.toml</button>
        <button type="button" data-again title="Drop what's typed here and fill the form from the file">Read the file again</button></div>
    </form>`;
  },

  draw(v) {
    const form = $('detail').querySelector('.packtoml form');
    if (!form) return;
    // a text field has \n line ends, whatever the file has
    const was = v.manifest.text;
    const plain = (s) => s.replace(/\r\n?/g, '\n');
    const area = form.elements.toml;
    const say = form.querySelector('.said');
    const draft = this.drafts.get(v.id);
    // set, not written into the page: a textarea drops a first empty line
    area.value = draft ? draft.now : plain(was);
    if (this.said && this.said.id === v.id) say.innerHTML = this.said.html;
    this.said = null;
    const base = draft ? draft.was : was;
    area.addEventListener('input', () => {
      if (area.value === plain(base) && base === was) this.drafts.delete(v.id);
      else this.drafts.set(v.id, { was: base, now: area.value });
    });
    form.querySelector('[data-again]').addEventListener('click', () => {
      this.drafts.delete(v.id);
      render();
    });
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      const now = area.value;
      say.className = 'said';
      if (now === plain(base)) { say.textContent = 'Nothing to save: the text is the same.'; return; }
      const buttons = form.querySelectorAll('button');
      // typing while it's saved would be lost when the page is drawn again
      area.readOnly = true;
      buttons.forEach((b) => { b.disabled = true; });
      say.textContent = 'Saving…';
      try {
        const r = await api(`edit/packs/${encodeURIComponent(v.id)}`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ was: base, now }),
        });
        this.drafts.delete(v.id);
        this.said = { id: v.id, html: `${esc(r.done)}
          ${r.warnings.length ? `<div class="error">The server won't start with the packs like this:<ul>${r.warnings.map((w) => `<li>${esc(w)}</li>`).join('')}</ul></div>` : ''}
          ${r.stale ? `<p class="error">This page couldn't be brought up to date: ${esc(r.stale)}</p>` : ''}` };
        cache.clear();
        meta = await api('meta');
        drawMeta();
        render();
      } catch (e) {
        say.className = 'said error';
        say.textContent = e.message;
        area.readOnly = false;
        buttons.forEach((b) => { b.disabled = false; });
      }
    });
  },
};

// ------------------------------------------------------------------ settings (smt serve --edit)

// smt's own configuration file, smt.toml. The server names the settings and describes them.
// The password never comes here: only whether the file has one. What's typed stays while
// other tabs are looked at; a save sends only what differs from the file.
const SETTINGS = {
  TABLES: { '': 'Which database', sqlite: 'SQLite', postgres: 'PostgreSQL', web: 'This page (smt serve)' },
  f: null,

  async draw() {
    // back from another tab: what was typed is still there
    if (this.f && Object.keys(this.changes()).length) return;
    try {
      this.show(await api('edit/settings'));
    } catch (e) {
      this.f = null;
      $('settings').innerHTML = `<h1>Settings</h1><p class="error" role="alert">${esc(e.message)}</p>
        <button type="button">Read the file again</button>`;
      $('settings').querySelector('button').addEventListener('click', () => this.draw());
    }
  },

  show(f) {
    this.f = f;
    const cards = Object.entries(this.TABLES).map(([t, title]) => `<section class="card" aria-label="${esc(title)}"><h2>${esc(title)}</h2>
      ${f.settings.filter((s) => s.table === t).map((s) => this.field(s)).join('')}</section>`).join('');
    $('settings').innerHTML = `
      <h1>Settings</h1>
      <p class="sub">smt's own configuration file: <code>${esc(f.path)}</code></p>
      <p>A change takes effect the next time <code>smt serve</code> is started. Empty a field to take
        its setting out of the file: its default is used then.</p>
      <form autocomplete="off">${cards}
        <div class="said" role="status"></div>
        <div class="save"><button>Save the settings</button>
          <button type="button" data-again title="Drop what's typed here and fill the form from the file">Read the file again</button></div>
      </form>`;
    const form = $('settings').querySelector('form');
    form.addEventListener('submit', (ev) => { ev.preventDefault(); this.save(); });
    form.querySelector('[data-again]').addEventListener('click', () => { this.f = null; this.draw(); });
    form.addEventListener('input', () => this.typed());
    this.typed();
  },

  field(s) {
    const id = 'set-' + s.key.replace('.', '-');
    const about = `<p id="${id}-about">${esc(s.about)} Default: ${esc(s.default)}.</p>
      ${s.given ? `<p class="given">This run has it from the command line (${esc(s.given)}), over the file.</p>` : ''}`;
    const at = `id="${id}" name="${esc(s.key)}" aria-describedby="${id}-about"`;
    if (s.kind === 'secret') {
      const pick = (v, label, on) => `<label><input type="radio" name="secret" value="${v}"${on ? ' checked' : ''}> ${label}</label>`;
      return `<div class="setting" role="group" aria-labelledby="${id}-name">
        <span class="name" id="${id}-name">${esc(s.label)}</span>
        <div class="choices">${s.set
          ? pick('keep', 'Keep the one that is set', true) + pick('new', 'Type a new one') + pick('remove', 'Remove it')
          : pick('keep', 'None is set', true) + pick('new', 'Type one')}</div>
        <input type="password" ${at} aria-label="New password" placeholder="New password" autocomplete="new-password" required hidden disabled>
        ${about}</div>`;
    }
    const value = esc(s.value ?? '');
    let input;
    if (s.kind === 'backend') {
      input = `<select ${at}>${[['', 'Not set'], ['sqlite', 'SQLite'], ['postgres', 'PostgreSQL']].map(([v, l]) =>
        `<option value="${v}"${v === (s.value ?? '') ? ' selected' : ''}>${l}</option>`).join('')}</select>`;
    } else if (s.kind === 'port' || s.kind === 'seconds') {
      input = `<input type="number" ${at} step="1" ${s.kind === 'port' ? 'min="1" max="65535"' : 'min="0"'} value="${value}">`;
    } else {
      input = `<input type="text" ${at} spellcheck="false" value="${value}">`;
    }
    const open = s.kind === 'listen'
      ? '<p data-open>With an address other machines can reach, such as 0.0.0.0:8470, <code>smt serve --edit</code> refuses to start.</p>' : '';
    return `<div class="setting"><label for="${id}">${esc(s.label)}</label>${input}${open}${about}</div>`;
  },

  form: () => $('settings').querySelector('form'),

  // What the fields say now: the password's field with its choice, the listen warning.
  typed() {
    const form = this.form();
    const pw = form.elements['postgres.password'];
    const on = form.elements.secret.value === 'new';
    pw.hidden = pw.disabled = !on;
    if (!on) pw.value = '';
    const at = form.elements['web.listen'].value.trim();
    form.querySelector('[data-open]').classList.toggle('bad', !!at && !/^(127(\.\d+){3}|\[::1\]):\d+$/.test(at));
  },

  // The settings that differ from the file's; null takes one out.
  changes() {
    const form = this.form();
    const out = {};
    if (!form) return out;
    for (const s of this.f.settings) {
      const el = form.elements[s.key];
      if (s.kind === 'secret') {
        const pick = form.elements.secret.value;
        if (pick === 'new') out[s.key] = el.value;
        if (pick === 'remove') out[s.key] = null;
        continue;
      }
      const was = String(s.value ?? '');
      if (el.value === was) continue;
      const v = el.value.trim();
      out[s.key] = v === '' ? null : el.type === 'number' ? Number(v) : v;
    }
    return out;
  },

  async save() {
    const form = this.form();
    const changes = this.changes();
    const say = (html, bad) => {
      const p = this.form().querySelector('.said');
      p.className = bad ? 'said error' : 'said';
      p.innerHTML = html;
    };
    if (!Object.keys(changes).length) { say('Nothing to save: no setting is different.'); return; }
    const buttons = form.querySelectorAll('button');
    buttons.forEach((b) => { b.disabled = true; });
    say('Saving…');
    try {
      const r = await api('edit/settings', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ version: this.f.version, changes }),
      });
      this.show(r.form);
      say(`${esc(r.done)} It takes effect the next time <code>smt serve</code> is started.
        ${r.warnings.length ? `<ul>${r.warnings.map((w) => `<li>${esc(w)}</li>`).join('')}</ul>` : ''}`);
    } catch (e) {
      say(esc(e.message), true);
      buttons.forEach((b) => { b.disabled = false; });
    }
  },
};

// The class page's experience table: the server works it out for the race chosen, which is
// kept while moving between classes.
let expRace = '';

function classExp(v) {
  if (!v.races.length) return '';
  const races = v.races.map((r) => `<option value="${r.id}"${String(r.id) === expRace ? ' selected' : ''}>${esc(r.name)} (${pct(r.exp)})</option>`).join('');
  return `<select id="exprace" aria-label="Race"><option value="">Pick a race…</option>${races}</select><div id="exptable" aria-live="polite"></div>`;
}

function bindClassExp(v) {
  const pick = $('exprace'), out = $('exptable');
  if (!pick) return;
  const draw = async () => {
    const race = pick.value;
    if (!race) { out.innerHTML = ''; return; }
    let x;
    try {
      x = await api(`classes/${v.id}/exp?race=${race}`);
    } catch (e) {
      if (pick.value === race) out.innerHTML = `<p class="error">${esc(e.message)}</p>`;
      return;
    }
    if (pick.value !== race) return; // another race was chosen meanwhile
    out.innerHTML = `<p class="note">${pct(x.modifier)} together: ${esc(v.name)} ${pct(x.class_exp)}, ${esc(x.race.name)} ${pct(x.race_exp)}</p>
      <div class="explevels" tabindex="0" role="region" aria-label="Experience by level">${table(['Level', 'Total experience', 'From the level before'], x.levels.map((l) => [l.level, num(l.total), num(l.step)]))}</div>`;
  };
  pick.addEventListener('change', () => { expRace = pick.value; draw(); });
  draw();
}

const DETAILS = {
  packs(v) {
    const a = v.about;
    const needs = a && a.depends.map((d) => (d.installed
      ? `<a href="${href('packs', [encodeURIComponent(d.name)])}">${esc(d.name)}</a>`
      : `<span class="missing">${esc(d.name)} (not installed)</span>`)).join(', ');
    // the server made this HTML from the Markdown: no tag or address in it is the README's own
    const readme = v.readme ? `<div class="readme">${v.readme.html}</div>`
      : v.readme_error ? `<p class="error">${esc(v.readme_error)}</p>`
      : '<p class="empty">This pack has no README.md.</p>';
    return `<h1>${esc(v.name)}</h1>
      <p class="sub">${a ? `version ${esc(a.version)}` : 'pack'}</p>
      ${v.problem ? `<p class="error" role="alert">${esc(v.problem)}</p>` : ''}
      <div class="cards">
        ${a ? card('About', `${a.description ? `<p>${esc(a.description)}</p>` : ''}${dl([
          ['Needs packs', needs || '<span class="muted">none</span>'],
          ['Script API', esc(a.requires)],
          ['Published at', a.origin && esc(a.origin)],
        ])}`, true) : ''}
        ${card(v.readme ? v.readme.file : 'README.md', readme, true)}
        <section class="card wide packtoml" aria-label="pack.toml"><h2>pack.toml</h2>${PACKS.body(v)}</section>
      </div>`;
  },
  items(v) {
    const w = v.where;
    const sub = [v.type, v.worn && `worn on ${v.worn}`, `#${v.id}`].filter(Boolean).join(' · ');
    const stats = dl([
      ['Weapon', v.weapon && esc(v.weapon.type)],
      ['Damage', v.weapon && `${v.weapon.min}–${v.weapon.max}`],
      ['Speed', v.weapon && num(v.weapon.speed)],
      ['Armour', v.armour && esc(v.armour.type)],
      ['AC / DR', (v.ac || v.dr) ? `${v.ac} / ${v.dr}` : null],
      ['Accuracy', v.accuracy ? num(v.accuracy) : null],
      ['Strength', (v.weapon || v.armour) && (v.weapon || v.armour).strength ? num((v.weapon || v.armour).strength) : null],
      ['Weight', num(v.weight)],
      ['Charges', v.charges >= 0 ? num(v.charges) : null],
      ['Energy', v.energy ? num(v.energy) : null],
      ['Cost', `${num(v.cost.amount)} ${esc(v.cost.currency)} <span class="muted">(${esc(v.cost.value)}; a shop pays ${esc(v.cost.shop_pays)} at Charm 50)</span>`],
      ['Holds', v.cash && esc(v.cash)],
    ]);
    const rules = dl([
      ['Classes', v.classes.length ? links(v.classes) : 'any'],
      ['Races', v.races.length ? links(v.races) : 'any'],
      ['Negates', v.negates.length ? links(v.negates) : null],
      ['', chips(v.flags.map(esc))],
    ]);
    const shops = table(['Shop', 'Where', 'Price', 'Stock'], w.shops.map((s) => [link(s.shop), links(s.rooms), esc(s.price), `${s.stock ?? '?'} / ${s.max} ${live}`]));
    const drops = table(['Monster', 'How', 'Chance'], w.drops.map((d) => [link(d.monster), d.how, d.pct == null ? '' : d.pct + '%']));
    const where = [
      shops && `<h2>Sold at</h2>${shops}`,
      drops && `<h2>Carried by</h2>${drops}`,
      w.placed.length && `<h2>Placed in</h2>${links(w.placed)}`,
      w.exits.length && `<h2>Used on exits</h2>${w.exits.map((e) => `${link(e.room)} ${esc(e.dir)}`).join('<br>')}`,
      w.floor.length && `<h2>Lying in ${live}</h2>${w.floor.map((f) => `${link(f.room)}${f.hidden ? ' (hidden)' : ''}${f.count > 1 ? ' ×' + f.count : ''}`).join('<br>')}`,
    ].filter(Boolean).join('');
    const limited = v.limit > 0 ? dl([
      ['Copies allowed', num(v.limit)],
      ['In play', `${num(v.active)} ${live}`],
      ['Where', w.owners.map((o) => o.kind === 'room' ? link(o.room) : o.kind === 'character' ? (o.character ? link(o.character) : esc(o.name)) : o.kind === 'monster' ? (o.monster ? link(o.monster) : 'a monster') + ` <span class="muted">(active #${o.active})</span>` : 'unknown').join('<br>') || null],
    ]) : '';
    const desc = [
      v.description.length && `<pre class="desc">${esc(v.description.join('\n'))}</pre>`,
      v.hidden.length && `<p class="muted">Hidden (detect power ${v.detect}):</p><pre class="desc">${esc(v.hidden.join('\n'))}</pre>`,
      text(v.text),
    ].filter(Boolean).join('');
    const msgs = [v.weapon && msg(v.weapon.hit, 'Hit'), v.weapon && msg(v.weapon.miss, 'Miss'), msg(v.destroy_message, 'Used up')].filter(Boolean).join('');
    return `<h1>${esc(v.name)}</h1><p class="sub">${esc(sub)}</p><div class="cards">
      ${card('Stats', stats)}
      ${card('Who can use it', rules)}
      ${card('Abilities', abilities(v.abilities))}
      ${card('Limited', limited)}
      ${card('Where to get it', where || '<span class="muted">No shop, monster or room has it.</span>', true)}
      ${card('Description', desc, true)}
      ${card('Combat text', msgs, true)}
    </div>${raw(v.raw)}`;
  },

  monsters(v) {
    const sub = [v.orphan && 'orphaned', v.type, v.align, v.undead && 'undead', v.role, `${num(v.xp)} XP (${num(v.exp)} × ${num(v.level)})`, `#${v.id}`].filter(Boolean).join(' · ');
    const combat = dl([
      ['HP', `${num(v.hp)} <span class="muted">(+${num(v.hp_regen)} a tick)</span>`],
      ['AC / DR', `${v.ac} / ${v.dr}`],
      ['Magic res.', num(v.mr)],
      ['Backstab def.', num(v.bs_defense)],
      ['Energy', num(v.energy)],
    ]);
    const atk = table(['Attack', 'Chance', 'Detail'], v.attacks.map((a) => {
      if (a.kind === 'spell') return ['Spell', `${a.pct}%`, `${link(a.spell)}, cast ${a.cast_pct}% at level ${a.level}`];
      if (a.kind === 'rob') return ['Rob', `${a.pct}%`, `accuracy ${a.accuracy}`];
      return ['Hit', `${a.pct}%`, `${a.min}–${a.max}, accuracy ${a.accuracy}, energy ${a.energy}${a.hit_spell ? ', on hit ' + link(a.hit_spell) : ''}${msg(a.hit, 'Hit')}`];
    }));
    const casts = table(['Spell', 'Chance', 'Level'], v.casts.map((c) => [link(c.spell), `${c.pct}%`, c.level]))
      + table(['Cast by a pack\'s script', 'When'], v.script_casts.map((c) => [link(c.spell), esc(c.when)]));
    const loot = dl([
      ['Weapon', v.weapon && link(v.weapon)],
      ['Worn', v.worn && link(v.worn)],
      ['Carries', v.carried.length ? v.carried.map((c) => `${link(c.item)} ${c.pct}%`).join('<br>') : null],
      ['Cash', esc(v.cash)],
    ]);
    const behaviour = dl([
      ['Follows', `${v.follow_pct}%`],
      ['Group', `${esc(v.role)}${v.max_follow ? `, takes ${v.max_follow} along` : ''}`],
      ['Generation index', num(v.genindex)],
      ['Most alive', v.max_alive ? num(v.max_alive) : 'no limit'],
      ['Regenerates', `${num(v.regen_hours)} h`],
      ['Charm', `level ${v.charm_level}, resists ${v.charm_res}`],
      ['When made', v.create_spell && link(v.create_spell)],
      ['When killed', v.death_spell && link(v.death_spell)],
    ]);
    const where = dl([
      ['Lairs', v.lairs.length ? links(v.lairs) : null],
      ['NPC of', v.npc_of.length ? links(v.npc_of) : null],
      ['Summoned by', v.summoned.length ? v.summoned.map((s) => `${link(s.link)} <span class="muted">${esc(s.how)}</span>`).join('<br>') : null],
      ['Alive now', v.alive == null ? null : `${num(v.alive)} ${live}`],
      ['Last killed', v.killed_at ? new Date(v.killed_at * 1000).toLocaleString() + ' ' + live : null],
      ['Where now', v.active.length ? v.active.map((a) => `${link(a.room)} <span class="muted">${a.hp}/${a.maxhp} HP</span>`).join('<br>') + ' ' + live : null],
    ]);
    const talk = [v.description.length && `<pre class="desc">${esc(v.description.join('\n'))}</pre>`, v.talk && `<p class="muted">Talk</p>${text(v.talk)}`, v.random && `<p class="muted">Random</p>${text(v.random)}`, msg(v.arrive, 'Arrives'), msg(v.death, 'Dies')].filter(Boolean).join('');
    return `<h1>${esc(v.name)}</h1><p class="sub">${esc(sub)}</p><div class="cards">
      ${card('Combat', combat)}
      ${card('Loot', loot)}
      ${card('Attacks', atk, true)}
      ${card('Casts', casts)}
      ${card('Abilities', abilities(v.abilities))}
      ${card('Behaviour', behaviour)}
      ${card('Where', where || (v.orphan
        ? '<span class="muted">Orphaned: no room spawns it, no lair makes it and nothing summons it.</span>'
        : '<span class="muted">Spawns in rooms by its type and level.</span>'))}
      ${card('Description and text', talk, true)}
    </div>${raw(v.raw)}`;
  },

  classes(v) {
    const sub = [`${pct(v.exp)} experience`, v.magic === 'None' ? 'no magic' : v.magic, `#${v.id}`].join(' · ');
    const stats = dl([
      ['Hit points', `${num(v.hp_base)} a level, plus up to ${num(v.hp_random)} at random`],
      ['Experience', pct(v.exp)],
      ['Combat', num(v.combat)],
      ['Weapons', esc(v.weapons)],
      ['Armour', `up to ${esc(v.armour)}`],
      ['Magic', v.magery === 'None' ? 'none' : `${esc(v.magery)}, level ${v.magelvl}`],
      ['Characters', num(v.characters)],
    ]);
    const titles = v.titles && v.titles.length
      ? table(['Levels', 'Title'], v.titles.map((t) => [t.from === t.to ? t.from : `${t.from}–${t.to}`, esc(t.male) + (t.female ? ` <span class="muted">/ ${esc(t.female)}</span>` : '')]))
        + `<p class="muted">Past level ${v.titles[v.titles.length - 1].to}, the game's built-in title.</p>`
      : '';
    const trainers = table(['Trainer', 'Levels', 'Where'], v.trainers.map((t) => [link(t.shop), `${t.min}–${t.max}`, links(t.rooms)]));
    const spells = table(['Spell', 'Command', 'Level', 'Magic level', 'Mana'], v.spells.map((s) => [link(s.spell), esc(s.short), s.level, s.magelvl, s.mana]));
    return `<h1>${esc(v.name)}</h1><p class="sub">${esc(sub)}</p><div class="cards">
      ${card('Class', stats)}
      ${card('Abilities', abilities(v.abilities))}
      ${card('Trained at', trainers)}
      ${card('Experience by level', classExp(v), true)}
    </div>
    <div class="pair">
      ${card('Level titles', titles)}
      ${v.help ? card('Help', screen(v.help)) : ''}
    </div>
    <div class="cards">
      ${card(`Spells it can cast (${v.spells.length})`, spells, true)}
      ${card(`Items only some classes may use, this one among them (${v.items.length})`, v.items.length ? links(v.items) : '', true)}
    </div>${raw(v.raw)}`;
  },

  races(v) {
    const sub = [`${pct(v.exp)} experience`, `#${v.id}`].join(' · ');
    const stats = dl([
      ['Experience', pct(v.exp)],
      ['Hit points', `${v.hp > 0 ? '+' : ''}${num(v.hp)} a level`],
      ['Character points', `${num(v.cp)} to start`],
      ['Characters', num(v.characters)],
    ]);
    const range = table(['Stat', 'Min', 'Max'], v.stats.map((s) => [esc(s.stat), num(s.min), num(s.max)]));
    return `<h1>${esc(v.name)}</h1><p class="sub">${esc(sub)}</p><div class="cards">
      ${card('Race', stats)}
      ${card('Stats', range)}
      ${card('Abilities', abilities(v.abilities))}
      ${card(`Items only some races may use, this one among them (${v.items.length})`, v.items.length ? links(v.items) : '', true)}
    </div>
    ${v.help ? `<div class="solo">${card('Help', screen(v.help))}</div>` : ''}${raw(v.raw)}`;
  },

  spells(v) {
    const sub = [v.orphan && 'orphaned: no class learns it and nothing uses it', v.cmd && `"${v.cmd}"`, v.school === 'None' ? 'no school' : `${v.school} ${v.magelvl}`, v.level ? `level ${v.level}` : 'not learned (level 0)', `#${v.id}`].filter(Boolean).join(' · ');
    const grow = (inc, lvls) => (lvls > 0 && inc ? `, +${inc} every ${lvls === 1 ? 'level' : lvls + ' levels'}` : '');
    const d = v.duration;
    const stats = dl([
      ['Command', v.cmd ? esc(v.cmd) : ''],
      ['School', v.school === 'None' ? 'none' : `${esc(v.school)}, magic level ${v.magelvl}`],
      ['Level', v.level ? num(v.level) : 'none: monsters, items and rooms only'],
      ['Mana', num(v.mana)],
      ['Energy', num(v.energy)],
      ['Difficulty', v.difficulty >= 200 ? `${v.difficulty} (never fails)` : num(v.difficulty)],
      ['Type', esc(v.type)],
      ['Target', esc(v.target)],
      ['Element', v.element ? esc(v.element) : ''],
      ['Resisted', v.resist ? `${esc(v.resist.when)}, by ${esc(v.resist.stat)}` : 'never'],
      ['Value', `${v.value.min}–${v.value.max}${grow(v.value.mininc, v.value.minlvls) && ' (min' + grow(v.value.mininc, v.value.minlvls) + ')'}${grow(v.value.maxinc, v.value.maxlvls) && ' (max' + grow(v.value.maxinc, v.value.maxlvls) + ')'}`],
      ['Duration', d.base || d.inc ? `${d.base} rounds${grow(d.inc, d.lvls)}` : ''],
      ['Level cap', v.levelcap ? `counts the caster as level ${v.levelcap} at most` : ''],
    ].filter(([, x]) => x !== ''));
    const strength = v.strength.length > 1
      ? table(['Caster level', 'Value', 'Duration'], v.strength.map((s) => [s.level, `${s.min}–${s.max}`, s.duration ? `${s.duration} rounds` : '']))
        + '<p class="muted">Before the caster\'s spell damage and duration bonuses. A duration below level × ' + d.reroll + ' is re-rolled up to it.</p>'
      : '';
    const u = v.used;
    const how = (list, key) => table(['', 'How'], list.map((x) => [link(x[key]), esc(x.how)]));
    return `<h1>${esc(v.name)}</h1><p class="sub">${esc(sub)}</p>
    ${v.description ? `<p>${esc(v.description)}</p>` : ''}<div class="cards">
      ${card('Spell', stats)}
      ${card('Strength by caster level', strength)}
      ${card('Abilities', abilities(v.abilities))}
      ${card('Messages', msg(v.messages, 'Cast'))}
      ${card('Classes that learn it', v.classes.length ? links(v.classes) : '')}
      ${card(`Monsters (${u.monsters.length})`, u.monsters.length ? how(u.monsters, 'monster') : '', true)}
      ${card(`Items (${u.items.length})`, u.items.length ? how(u.items, 'link') : '', true)}
      ${card(`Spells (${u.spells.length})`, u.spells.length ? how(u.spells, 'link') : '')}
      ${card(`Rooms (${u.rooms.length})`, u.rooms.length ? how(u.rooms, 'room') : '', true)}
    </div>${raw(v.raw)}`;
  },

  rooms(v) {
    const rules = (r) => (r ? `<div class="muted">${esc(r.type)}, ${esc(r.state)} ${live}${r.links.map((l) => ` · ${esc(l.label)}: ${link(l.link)}`).join('')}<br>${r.rules.map(esc).join('<br>')}</div>` : '');
    const exits = table(['Exit', 'To', 'How'], v.exits.map((e) => [esc(e.dir), e.to ? link(e.to) : '<span class="muted">(action)</span>', esc(e.kind) + (e.refs.length ? ' → ' + links(e.refs) : '') + rules(e.rules)]));
    const s = v.spawns;
    const spawns = s ? `<p class="muted">${esc(s.note)}${s.max ? `; ${s.max} at most` : ''}.</p>${links(s.monsters)}` : '';
    const g = v.lair && v.lair.group;
    const lair = v.lair ? dl([
      ['Most at once', num(v.lair.max)],
      ['Monsters', links(v.lair.monsters)],
      v.lair.scripted ? ['Filled by', 'a pack\'s script'] : ['Group', esc(v.lair.code)],
      ['Avg exp', g && num(g.AvgExp)],
      ['Avg damage', g && `${num(g.AvgDmg)} <span class="muted">(${num(g.AvgDmgPhys)} physical, ${num(g.AvgDmgSpell)} spell)</span>`],
      ['Avg HP / AC / DR / MR', g && `${num(g.AvgHP)} / ${num(g.AvgAC)} / ${num(g.AvgDR)} / ${num(g.AvgMR)}`],
      ['Lairs in group', g && num(g.TotalLairs)],
      ['Avg walk', g && num(g.AvgWalk)],
    ]) : '';
    const d = v.db || {};
    const specials = dl([
      ['Type', esc(d.type)],
      ['NPC', v.npc && link(v.npc)],
      ['Shop', v.shop && link(v.shop)],
      ['Room spell', v.spell && link(v.spell)],
      ['Pick-lock trap', d.pick_trap && link(d.pick_trap)],
      ['Light', v.light ? num(v.light) : null],
      ['Regen delay', v.delay ? `${v.delay} min` : null],
      ['Gang house', d.gang_house ? num(d.gang_house) : null],
      ['Death room', d.death_room ? num(d.death_room) : null],
      ['Command', v.command && text(v.command)],
    ]);
    const l = v.live;
    const here = dl([
      ['Monsters', l.monsters.length ? l.monsters.map((m) => `${link(m.monster)} <span class="muted">${m.hp}/${m.maxhp} HP</span>`).join('<br>') : null],
      ['On the floor', l.floor.filter((f) => !f.hidden).map((f) => link(f.item) + (f.count > 1 ? ' ×' + f.count : '')).join(', ') || null],
      ['Hidden', l.floor.filter((f) => f.hidden).map((f) => link(f.item) + (f.count > 1 ? ' ×' + f.count : '')).join(', ') || null],
      ['Coins', l.coins && l.coins !== '0c' ? esc(l.coins) : null],
      ['Hidden coins', l.hidden_coins && l.hidden_coins !== '0c' ? esc(l.hidden_coins) : null],
    ]);
    return `<a class="button onmap" href="${href('map', [v.map, v.room])}" title="Open the map with this room in the middle">Show on map</a>
    <h1>${esc(v.name)}</h1><p class="sub">Map ${v.map}, room ${v.room}</p><div class="cards">
      ${card('Description', v.description.length ? `<pre class="desc">${esc(v.description.join('\n'))}</pre>` : '<span class="muted">No description.</span>', true)}
      ${card('Exits', exits || '<span class="muted">No exits.</span>', true)}
      ${card('Lair', lair)}
      ${v.lair ? '' : card('Monsters it makes', spawns)}
      ${card('Here', specials)}
      ${card('Placed items', v.placed.length ? links(v.placed) : '')}
      ${card('Now', here ? here.replace('<dl>', `<dl><dt></dt><dd>${live}</dd>`) : '')}
      ${card('Leads here', v.linked_from.length ? v.linked_from.map((x) => `${link(x.room)} ${esc(x.dir)}`).join('<br>') : '')}
    </div>${raw(v.raw)}`;
  },

  characters(v) {
    const [sh, pr, eq, mg, mo, so, lo] = [v.sheet, v.progress, v.equipment, v.magic, v.money, v.social, v.location];
    const sub = [v.sex, v.race && link(v.race), v.class && link(v.class), `level ${v.level}`, `#${v.id}`].filter(Boolean).join(' · ');
    const of = ([a, b]) => `${num(a)} / ${num(b)}`;
    const stats = table(['Stat', 'Base', 'Now'], sh.stats.map((s) => [esc(s.stat), num(s.base), num(s.now)]));
    const vitals = dl([
      ['Hit points', of(sh.hp)],
      [sh.mana_label, sh.mana && of(sh.mana)],
      ['Energy', of(sh.energy)],
      ['Magic resistance', of(sh.mr)],
      ['Weight', `${of(sh.weight)}${sh.encumbrance ? ` <span class="muted">(${sh.encumbrance}% encumbered)</span>` : ''}`],
      ['AC bonus', sh.ac_bonus ? `${sh.ac_bonus > 0 ? '+' : ''}${sh.ac_bonus}` : null],
      ['DR bonus', sh.dr_bonus ? `${sh.dr_bonus > 0 ? '+' : ''}${sh.dr_bonus}` : null],
    ]);
    const skills = table(['Skill', 'Value'], sh.skills.map((s) => [esc(s.skill), num(s.value)]));
    const progress = dl([
      ['Experience', num(pr.exp)],
      ['To next level', pr.exp_to_next == null ? '<span class="muted">unknown: no such class or race</span>' : `${num(pr.exp_to_next)} <span class="muted">(at ${num(pr.exp_needed)})</span>`],
      ['Lives', num(pr.lives)],
      ['Character points', `${num(pr.cp)} unspent, ${num(pr.total_cp)} in all`],
      ['Time played', esc(pr.played)],
      ['Last on', pr.last_on ? when(pr.last_on) : 'never'],
      ['Last death', pr.last_death ? when(pr.last_death) : 'never'],
    ]);
    const held = (xs) => xs.length
      ? xs.map((x) => `${link(x.item)}${x.uses ? ` <span class="muted">(${x.uses} uses)</span>` : ''}`).join('<br>')
      : '';
    const worn = table(['Worn on', 'Item'], eq.worn.map((x) => [esc(x.slot), `${link(x.item)}${x.uses ? ` <span class="muted">(${x.uses} uses)</span>` : ''}`]));
    const cast = table(['Spell', 'Value', 'Rounds left'], mg.in_effect.map((x) => [link(x.spell), num(x.value), num(x.rounds)]));
    const banks = table(['Bank', 'Balance', 'Loan'], mo.banks.map((b) => [link(b.bank), esc(b.balance), esc(b.loan ?? 'none')]));
    const d = so.description;
    const r = so.registry;
    const social = dl([
      ['Gang', so.gang ? (so.gang.missing ? `${esc(so.gang.name)} <span class="muted">(no such gang)</span>` : link(so.gang)) : 'none'],
      ['Title', v.title_text ? screen(v.title) : null],
      ['Hair', esc(so.hair)],
      ['Eyes', esc(so.eyes)],
      ['Alignment', `${esc(so.alignment)} <span class="muted">(${num(so.evil)} evil points)</span>`],
    ]);
    const registry = r ? dl([
      ['Age', r.age ? `${num(r.age)} <span class="muted">(set by hand)</span>` : '<span class="muted">worked out from time played</span>'],
      ['Registry lines', r.has_lines ? screen(r.lines) : null],
    ]) : '';
    return `<h1>${esc(v.name)}</h1><p class="sub">${sub}</p><div class="cards">
      ${card('Sheet', vitals + stats)}
      ${card('Skills', skills)}
      ${card('Progress', progress)}
      ${card('Money', dl([['Carried', esc(mo.carried)]]) + (banks ? banks : ''))}
      ${card('Equipment', dl([['Wielding', eq.weapon ? link(eq.weapon) : 'nothing']]) + worn, true)}
      ${card(`Inventory (${eq.inventory.length})`, held(eq.inventory), true)}
      ${card(`Key ring (${eq.keys.length})`, held(eq.keys), true)}
      ${card('Spells in effect', cast ? `${cast}<p class="muted">Rounds left, ${live}.</p>` : '')}
      ${card(`Spellbook (${mg.spellbook.length})`, mg.spellbook.length ? links(mg.spellbook) : '')}
      ${card('Abilities', abilities(mg.abilities))}
      ${card('Social', social + registry, true)}
      ${d ? card('Description', `${screen(d.text)}<p class="muted">${d.approved ? 'Approved by a sysop' : 'Not yet approved'} · changed ${when(d.updated)}</p>`, true) : ''}
      ${card('Location', `${link(lo.room)} <a class="button" href="${href('map', [lo.room.map, lo.room.room])}" title="Open the map with this room in the middle">Map</a>`
        + (lo.trail.length ? `<h4>Recent rooms</h4>${lo.trail.map(link).join('<br>')}` : ''), true)}
    </div>${raw(v.raw)}`;
  },

  help(v) {
    if (v.kind === 'social') {
      const texts = table(['When', 'Text'], v.texts.map((t) => [esc(t.who), screen(t.text)]));
      return `<h1>${esc(v.name)}</h1><p class="sub">Social action</p><div class="cards">
        ${card('Takes', v.targets.length ? chips(v.targets.map(esc)) : '<span class="muted">nothing: it is not an action</span>')}
        ${card('Texts', texts ? `<p class="muted">Each <code>%s</code> is replaced by a name when the action is played.</p>${texts}` : '<span class="muted">No texts.</span>', true)}
      </div>${raw(v.raw)}`;
    }
    return `<h1>${esc(v.name)}</h1><p class="sub">Help topic · #${v.id}</p>
      <div class="solo">${card('Text', screen(v.text))}</div>${raw(v.raw)}`;
  },

  shops(v) {
    const sub = [v.type, `#${v.id}`, v.markup ? `${v.markup}% markup` : 'no markup'].join(' · ');
    const where = v.rooms.length
      ? v.rooms.map((r) => `${link(r)} <a class="button" href="${href('map', [r.map, r.room])}" title="Open the map with this room in the middle">Map</a>`).join('<br>')
      : '<span class="muted">No room has this shop.</span>';
    const t = v.training;
    const training = t ? dl([['Levels', `${t.min}–${t.max}`], ['Class', t.class ? link(t.class) : 'any']]) : '';
    if (v.gang) {
      return `<h1>${esc(v.name)}</h1><p class="sub">${esc(sub)}</p><div class="cards">
        ${card('Where', where, true)}
        ${card('Goods', '<span class="muted">A gang shop: its shelves hold what the gang stocks. Not shown yet.</span>', true)}
      </div>${raw(v.raw)}`;
    }
    const sells = table(['Item', 'Price', 'Stock', 'Restocks'], v.sells.map((x) => [link(x.item), esc(x.price ?? '?'), `${x.stock ?? '<span class="muted" title="No stock recorded">?</span>'} / ${x.max}`, esc(x.restock)]));
    const buys = table(['Item', 'Pays', ''], v.buys.map((x) => [link(x.item), esc(x.pays ?? '?'), x.only_buys ? '<span class="chip" title="Its slot has no room on the shelf: the shop buys it and never sells it">buys only</span>' : '']));
    const onlyBuys = v.buys.filter((x) => x.only_buys).length;
    return `<h1>${esc(v.name)}</h1><p class="sub">${esc(sub)}</p><div class="cards">
      ${card('Where', where, true)}
      ${v.description.length ? card('Description', `<pre class="desc">${esc(v.description.join('\n'))}</pre>`, true) : ''}
      ${card('Trains', training)}
      ${card(`Sells (${v.sells.length})`, sells
        ? `<p class="muted">Prices at Charm 50, with the markup. Stock ${live}.</p>${sells}`
        : '<span class="muted">Nothing on its shelves.</span>', true)}
      ${card(`Buys (${v.buys.length})`, buys
        ? `<p class="muted">The shop buys only what its slots list, and pays at Charm 50.${onlyBuys ? ` ${onlyBuys} of these it never sells: their slots have no room on the shelf.` : ''}</p>${buys}`
        : '<span class="muted">Buys nothing.</span>', true)}
    </div>${raw(v.raw)}`;
  },
  gangs(v) {
    const sub = [`#${v.id}`, v.founded && `founded ${v.founded}`, `${num(v.members_recorded)} ${v.members_recorded === 1 ? 'member' : 'members'} recorded`].filter(Boolean).join(' · ');
    const overflow = v.overexp || v.overflows ? ` <span class="muted">(+${num(v.overexp)} past the cap${v.overflows ? `, wrapped ${num(v.overflows)}×` : ''})</span>` : '';
    const facts = dl([
      ['Leader', v.leader_link ? link(v.leader_link) : esc(v.leader)],
      ['Experience', num(v.exp) + overflow],
      ['Founded', esc(v.founded)],
      ['Flags', v.flags.length ? chips(v.flags.map(esc)) : '<span class="muted">none</span>'],
    ]);
    const h = v.house;
    const house = h
      ? `<p>${esc(h.name)}</p>${h.rooms.length ? h.rooms.map(link).join('<br>') : '<span class="muted">No room is set up as this house.</span>'}`
      : '<span class="muted">The gang holds no gang house: none of its members carries a deed.</span>';
    const members = table(['Member', 'Level', 'Class', 'Race', ''], v.members.map((m) => [link(m.character), num(m.level), link(m.class), link(m.race), m.leader ? '<span class="chip">leader</span>' : '']));
    return `<h1>${esc(v.name)}</h1><p class="sub">${esc(sub)}</p><div class="cards">
      ${card('Gang', facts)}
      ${card('Gang house', house)}
      ${card(`Members (${v.members.length})`, members || '<span class="muted">No character is in this gang.</span>', true)}
    </div>${raw(v.raw)}`;
  },
};

// ------------------------------------------------------------------ map
//
// The server lays the rooms out (MudPlay's layout, src/web/map.rs): each room a cell, north
// up, one floor at a time. This draws them on a canvas as MudPlay's map does, with d3's zoom
// for dragging and zooming. A room's centre is at (x, y) × TILE in map space.

const TILE = 24;
const DETAIL_PX = 8; // below this many pixels a cell, arrowheads and spell bars are left out
const C = {
  bg: '#0E0E0E', tile: '#1E1E1E', tileEdge: '#2A2A2A',
  room: ['#9B9B9B', '#D0D0D0'], lair: ['#8E4F7B', '#B36F9C'], shop: ['#4A7791', '#6A9CB6'],
  spell: ['#6428A0', '#9C70CC'], up: ['#00C800', '#00A000'], down: ['#DCDC00', '#B4B400'],
  both: ['#FFB432', '#FFD250'], picked: ['#E0A000', '#FFD24D'], badgeEdge: '#141414',
  exit: '#C0C0C0', bridge: '#8A8A8A', trap: '#DC3C3C', action: '#8B008B', hidden: '#008B8B', wall: '#9C70CC',
  ring: '#FFD24D', dot: '#FFE03A', dotEdge: '#3A1F00',
};
const STEP = { N: [0, -1], S: [0, 1], E: [1, 0], W: [-1, 0], NE: [1, -1], NW: [-1, -1], SE: [1, 1], SW: [-1, 1] };

// The map tab's state, kept while other tabs are shown so it comes back as it was left.
const MAP = {
  data: null,   // the layout shown
  origin: null, // the room it was laid out from, '1/1'
  sel: null,    // the room picked, '1/14'
  at: new Map(), byKey: new Map(),
  zoom: null, t: null, w: 0, h: 0, dpr: 1,
  show: { lair: true, shop: true, spell: true },
  pending: null,
};
const keyOf = (r) => `${r.map}/${r.room}`;

function initMap() {
  if (MAP.zoom) return;
  const canvas = $('map');
  MAP.t = d3.zoomIdentity;
  MAP.zoom = d3.zoom().scaleExtent([0.15, 6]).on('zoom', (e) => { MAP.t = e.transform; drawCanvas(); });
  d3.select(canvas).call(MAP.zoom).on('dblclick.zoom', null);
  new ResizeObserver(() => { if (sizeCanvas()) drawCanvas(); }).observe($('mapwrap'));
  // d3's zoom swallows the click that ends a drag, so a click here is a pick. Its filter
  // leaves ctrl-clicks and right-clicks alone: those leave the map by the room's exits.
  canvas.addEventListener('click', (e) => {
    closeMenu();
    const r = roomAt(e);
    if (!r) return;
    if (e.ctrlKey || e.metaKey) {
      if (r.off.length === 1) leave(r.off[0]);
      else openMenu(r, e.offsetX, e.offsetY);
      return;
    }
    go('map', [r.map, r.room]);
  });
  canvas.addEventListener('contextmenu', (e) => {
    const r = roomAt(e);
    if (!r) return closeMenu();
    e.preventDefault();
    openMenu(r, e.offsetX, e.offsetY);
  });
  canvas.addEventListener('mousemove', (e) => hoverAt(roomAt(e)));
  canvas.addEventListener('mouseleave', () => hoverAt(null));
  const card = $('maphover');
  card.addEventListener('mouseenter', () => { clearTimeout(HOVER.timer); HOVER.inCard = true; });
  card.addEventListener('mouseleave', () => { HOVER.inCard = false; hoverAt(null); });
  document.addEventListener('mousedown', (e) => { if (!$('mapmenu').contains(e.target)) closeMenu(); });
  document.addEventListener('keydown', (e) => { if (e.key === 'Escape') closeMenu(); });
}

// ----- leaving the map by an exit: the context menu and ctrl-click

const ARROW = { north: '↑', south: '↓', east: '→', west: '←', northeast: '↗', northwest: '↖', southeast: '↘', southwest: '↙', up: '⤒', down: '⤓' };

function leave(x) {
  closeMenu();
  go('map', [x.map, x.room]);
}

function openMenu(r, x, y) {
  const el = $('mapmenu');
  const items = r.off.map((o, i) => {
    const where = o.map === r.map ? `room ${o.room}` : `map ${o.map}, room ${o.room}`;
    const what = o.dir === 'up' || o.dir === 'down' ? `Go ${o.dir}` : o.map !== r.map ? `Go to map ${o.map}` : `Go ${o.dir}`;
    return `<button type="button" role="menuitem" data-i="${i}">${ARROW[o.dir] || ''} ${what}: ${esc(o.name || 'an unnamed room')} <span class="muted">(${where})</span></button>`;
  });
  el.innerHTML = `<div class="head">${esc(r.name || 'Unnamed room')} · ${keyOf(r)}</div>
    ${items.length ? items.join('') : '<button type="button" disabled>No exits off this map</button>'}
    <div class="sep"></div>
    <button type="button" role="menuitem" data-act="pick">Pick this room</button>
    <button type="button" role="menuitem" data-act="rooms">Open in Rooms tab</button>
    ${r.shop ? '<button type="button" role="menuitem" data-act="shop">Open shop</button>' : ''}`;
  el.hidden = false;
  // keep it inside the map
  const w = $('mapwrap');
  el.style.left = Math.min(x, w.clientWidth - el.offsetWidth - 4) + 'px';
  el.style.top = Math.min(y, w.clientHeight - el.offsetHeight - 4) + 'px';
  el.querySelectorAll('button[data-i]').forEach((b) => b.addEventListener('click', () => leave(r.off[+b.dataset.i])));
  el.querySelector('[data-act=pick]').addEventListener('click', () => { closeMenu(); go('map', [r.map, r.room]); });
  el.querySelector('[data-act=rooms]').addEventListener('click', () => { closeMenu(); go('rooms', [r.map, r.room]); });
  const shop = el.querySelector('[data-act=shop]');
  if (shop) shop.addEventListener('click', () => { closeMenu(); go('shops', [r.shop]); });
  (el.querySelector('button:not(:disabled)') || el).focus();
  hoverAt(null);
}

function closeMenu() {
  $('mapmenu').hidden = true;
}

// ----- the hover card: what a room hides, what guards its exits and what it makes

const HOVER = { key: null, timer: null, inCard: false };

// Shows the card for room `r` after the pointer rests on it a moment (so sweeping across the
// map to the card doesn't change it); hides it a moment after the pointer leaves room and card.
function hoverAt(r) {
  const key = r ? keyOf(r) : null;
  if (key === HOVER.key) return clearTimeout(HOVER.timer);
  clearTimeout(HOVER.timer);
  if (!r) {
    HOVER.timer = setTimeout(() => {
      if (HOVER.inCard) return;
      HOVER.key = null;
      $('maphover').hidden = true;
    }, 350);
    return;
  }
  if (!$('mapmenu').hidden) return;
  HOVER.timer = setTimeout(() => showCard(r), 250);
}

async function showCard(r) {
  const key = keyOf(r), el = $('maphover');
  HOVER.key = key;
  const url = 'rooms/' + key;
  let v = cache.get(url);
  if (!v) {
    try { v = await api(url); } catch (e) { return; }
    cache.set(url, v);
  }
  if (HOVER.key !== key) return;
  el.innerHTML = cardHtml(v);
  el.hidden = false;
  // level with the room, kept inside the map
  const [, y] = screenOf(r.x, r.y), h = $('mapwrap').clientHeight;
  el.style.top = Math.max(10, Math.min(y - 30, h - el.offsetHeight - 10)) + 'px';

  function cardHtml(v) {
    const to = (e) => (e.to ? `${link(e.to)}` : '<span class="muted">(action)</span>');
    const rules = (e) => e.rules
      ? ` <span class="muted">· ${esc(e.rules.state)}</span>${e.rules.links.map((l) => ` · ${esc(l.label)}: ${link(l.link)}`).join('')}<ul>${e.rules.rules.map((x) => `<li class="rule">${esc(x)}</li>`).join('')}</ul>`
      : '';
    const exit = (e) => `<li><b>${esc(e.dir)}</b> → ${to(e)}${e.rules ? '' : ` <span class="muted">${esc(e.kind)}</span>`}${rules(e)}</li>`;
    const by = (g) => v.exits.filter((e) => e.rules && e.rules.group === g);
    const hidden = by('hidden'), locks = by('lock'), traps = by('trap');
    // the rest that asks something of the player: actions, words, items, tolls, gates by class…
    const other = v.exits.filter((e) => !e.rules && e.kind !== 'Normal');
    const section = (title, list) => (list.length ? `<h4>${title}</h4><ul>${list.map(exit).join('')}</ul>` : '');
    const s = v.spawns;
    const spawns = s ? `<h4>Monsters it makes</h4><p class="rule" style="margin:0 0 3px">${esc(s.note)}${s.max ? `; ${s.max} at most` : ''}.</p>${s.monsters.map(link).join(', ')}` : '';
    const npc = v.npc ? `<h4>Its own monster</h4>${link(v.npc)}` : '';
    const shop = v.shop ? `<h4>Shop</h4>${link(v.shop)}` : '';
    const body = shop + section('Hidden exits', hidden) + section('Doors and locks', locks) + section('Traps', traps)
      + section('Other exits that ask something', other) + spawns + npc;
    return `<h3>${esc(v.name || 'Unnamed room')}</h3><div class="muted">Map ${v.map} · Room ${v.room}${v.db && v.db.type && v.db.type !== 'Normal' ? ' · ' + esc(v.db.type) : ''}</div>
      ${body || '<p class="muted">Nothing hidden, locked or trapped, and no monsters made here.</p>'}`;
  }
}

// Fits the canvas to its box; true when the size changed.
function sizeCanvas() {
  const wrap = $('mapwrap'), canvas = $('map');
  const w = wrap.clientWidth, h = wrap.clientHeight, dpr = window.devicePixelRatio || 1;
  if (w === MAP.w && h === MAP.h && dpr === MAP.dpr) return false;
  Object.assign(MAP, { w, h, dpr });
  canvas.width = Math.round(w * dpr);
  canvas.height = Math.round(h * dpr);
  return true;
}

function setLayout(v) {
  MAP.data = v;
  MAP.origin = keyOf(v.origin);
  MAP.at = new Map(v.rooms.map((r) => [`${r.x},${r.y}`, r]));
  MAP.byKey = new Map(v.rooms.map((r) => [keyOf(r), r]));
}

function roomAt(e) {
  if (!MAP.data) return null;
  const [x, y] = MAP.t.invert([e.offsetX, e.offsetY]);
  return MAP.at.get(`${Math.round(x / TILE)},${Math.round(y / TILE)}`) || null;
}

const screenOf = (x, y) => [MAP.t.x + x * TILE * MAP.t.k, MAP.t.y + y * TILE * MAP.t.k];

function onScreen(key) {
  const r = MAP.byKey.get(key);
  if (!r) return false;
  const [x, y] = screenOf(r.x, r.y), m = TILE * MAP.t.k;
  return x > m && y > m && x < MAP.w - m && y < MAP.h - m;
}

function centre(key, smooth) {
  const r = MAP.byKey.get(key);
  if (!r) return drawCanvas();
  const k = MAP.t.k;
  const t = d3.zoomIdentity.translate(MAP.w / 2 - r.x * TILE * k, MAP.h / 2 - r.y * TILE * k).scale(k);
  const sel = d3.select($('map'));
  if (smooth) sel.transition().duration(350).call(MAP.zoom.transform, t);
  else sel.call(MAP.zoom.transform, t);
}

async function drawMap(r, entering) {
  initMap();
  sizeCanvas();
  drawMapTools(r.parts[0]);
  const [m, room] = r.parts;
  if (m == null) {
    if (MAP.sel) {
      history.replaceState(null, '', href('map', MAP.sel.split('/')));
      return drawMap({ ...r, parts: MAP.sel.split('/') }, entering);
    }
    MAP.data = null;
    drawCanvas();
    $('mappanel').innerHTML = '<p class="empty">Pick a map above, or open a room and press <b>Show on map</b>.</p>';
    return;
  }
  const want = room == null ? null : `${m}/${room}`;
  // A room of the layout shown needs nothing from the server.
  if (want && MAP.byKey.has(want)) return pick(want, entering, false);
  const url = room == null ? `map/${m}` : `map/${m}/${room}`;
  MAP.pending = url;
  let v = cache.get(url);
  if (!v) {
    try {
      v = await api(url);
    } catch (e) {
      $('mappanel').innerHTML = `<p class="error">${esc(e.message)}</p>`;
      return;
    }
    cache.set(url, v);
  }
  if (MAP.pending !== url) return;
  const key = keyOf(v.focus);
  if (room == null) history.replaceState(null, '', href('map', key.split('/')));
  setLayout(v);
  pick(key, true, true);
}

// Picks a room of the layout shown. The view moves to it when it was laid out anew, when
// the map was opened on another room than the one it was left on, or when it's off screen.
function pick(key, entering, fresh) {
  const was = MAP.sel;
  MAP.sel = key;
  drawTabs('map');
  drawMapTools(key.split('/')[0]);
  if (fresh) centre(key, false);
  else if ((entering && was !== key) || !onScreen(key)) centre(key, true);
  else drawCanvas();
  drawPanel(key);
}

function drawMapTools(map) {
  const el = $('maptools');
  const maps = cache.get('maps');
  if (!maps) {
    api('maps').then((m) => { cache.set('maps', m); drawMapTools(map); }).catch(() => {});
  }
  const d = MAP.data;
  const status = d
    ? `${num(d.rooms.length)} rooms on this floor · laid out from ${esc(MAP.origin)}${d.stubs ? ` · ${num(d.stubs)} exits don't lie flat` : ''}`
    : '';
  const box = (k, label) => `<label><input type="checkbox" data-show="${k}"${MAP.show[k] ? ' checked' : ''}> ${label}</label>`;
  el.innerHTML = `<select id="mappick" aria-label="Map"><option value="">Pick a map…</option>${(maps || []).map((m) =>
      `<option value="${m.map}"${String(m.map) === String(map) ? ' selected' : ''}>Map ${m.map} · ${esc(m.name || m.common || '')} (${num(m.rooms)})</option>`).join('')}</select>
    ${box('lair', 'Lairs')} ${box('shop', 'Shops')} ${box('spell', 'Room spells')}
    <span class="count">${status}</span>`;
  $('mappick').addEventListener('change', (e) => { if (e.target.value) go('map', [e.target.value]); });
  el.querySelectorAll('[data-show]').forEach((b) => b.addEventListener('change', () => {
    MAP.show[b.dataset.show] = b.checked;
    drawCanvas();
  }));
}

async function drawPanel(key) {
  const el = $('mappanel');
  el.dataset.key = key;
  const url = 'rooms/' + key;
  let v = cache.get(url);
  if (!v) {
    try { v = await api(url); } catch (e) { el.innerHTML = `<p class="error">${esc(e.message)}</p>`; return; }
    cache.set(url, v);
  }
  if (el.dataset.key !== key) return;
  const onMap = (to) => `<a href="${href('map', [to.map, to.room])}">${esc(to.name)}</a> <span class="muted">${to.map}/${to.room}</span>`;
  const exits = v.exits.map((e) => `<tr><td>${esc(e.dir)}</td><td>${e.to ? onMap(e.to) : '<span class="muted">(action)</span>'}</td><td class="muted">${e.kind === 'Normal' ? '' : esc(e.kind)}</td></tr>`).join('');
  const marks = [v.lair && 'lair', v.npc && 'NPC', v.spell && 'room spell'].filter(Boolean);
  const shop = v.shop && !v.shop.missing ? `<a class="button" href="${href('shops', [v.shop.id])}" title="What the shop sells and buys; the map stays as it is">Open shop</a>` : '';
  el.innerHTML = `<h1>${esc(v.name)}</h1><p class="sub">Map ${v.map}, room ${v.room}</p>
    <div class="actions"><a class="button" href="${href('rooms', [v.map, v.room])}" title="The room's page; the map stays as it is">Open in Rooms tab</a> ${shop}</div>
    ${v.shop ? `<p>Shop: ${link(v.shop)}</p>` : ''}
    ${marks.length ? chips(marks) : ''}
    <h2>Exits</h2>${exits ? `<table>${exits}</table>` : '<p class="muted">None.</p>'}
    <h2>Key</h2>${legend()}`;
}

function legend() {
  const node = ([fill, edge]) => `<i><b style="background:${fill};border-color:${edge}"></b></i>`;
  const line = (c, style = 'solid') => `<i><s style="border-top-color:${c};border-top-style:${style}"></s></i>`;
  return `<div class="legend">
    ${node(C.room)}<span>Room</span>${node(C.picked)}<span>Picked</span>
    ${node(C.lair)}<span>Lair</span>${node(C.shop)}<span>Shop</span>${node(C.spell)}<span>Room spell</span>
    ${node(C.up)}<span>Stairs up</span>${node(C.down)}<span>Stairs down</span>${node(C.both)}<span>Up and down</span>
    ${line(C.exit)}<span>Exit</span>${line(C.trap)}<span>Trapped (on the trapped room's half)</span>
    ${line(C.action)}<span>Needs a command or an action</span>${line(C.hidden)}<span>Hidden: search for it</span>
    ${line(C.bridge, 'dashed')}<span>Joined, but the rooms can't sit side by side</span>
    ${line(C.wall)}<span>Bar across: a spell fires on the way through</span>
  </div><p class="muted">An arrowhead marks a one-way exit. A short stub leads to a room this floor's layout couldn't place. Up and down go to another floor: pick them from the exits.</p>`;
}

function drawCanvas() {
  const canvas = $('map'), ctx = canvas.getContext('2d');
  ctx.setTransform(MAP.dpr, 0, 0, MAP.dpr, 0, 0);
  ctx.fillStyle = C.bg;
  ctx.fillRect(0, 0, MAP.w, MAP.h);
  const d = MAP.data;
  if (!d) return;
  const tp = TILE * MAP.t.k, half = tp / 2, details = tp >= DETAIL_PX;
  const seen = (x, y) => x > -tp * 5 && y > -tp * 5 && x < MAP.w + tp * 5 && y < MAP.h + tp * 5;
  if (details) {
    ctx.fillStyle = C.tile;
    ctx.strokeStyle = C.tileEdge;
    ctx.lineWidth = 1;
    for (const r of d.rooms) {
      const [x, y] = screenOf(r.x, r.y);
      if (!seen(x, y)) continue;
      ctx.fillRect(x - half, y - half, tp, tp);
      ctx.strokeRect(x - half + 0.5, y - half + 0.5, tp - 1, tp - 1);
    }
  }
  for (const l of d.links) {
    const a = screenOf(...l.a), b = screenOf(...l.b);
    if (!seen(...a) && !seen(...b)) continue;
    drawLink(ctx, l, a, b, tp, details);
  }
  let picked = null;
  for (const r of d.rooms) {
    const [x, y] = screenOf(r.x, r.y);
    if (!seen(x, y)) continue;
    if (keyOf(r) === MAP.sel) picked = [r, x, y];
    else drawNode(ctx, r, x, y, tp, false);
  }
  if (picked) drawNode(ctx, ...picked, tp, true);
}

function stroke(ctx, colour, width, dash, a, b) {
  ctx.strokeStyle = colour;
  ctx.lineWidth = width;
  ctx.setLineDash(dash);
  ctx.lineCap = dash.length ? 'round' : 'butt';
  ctx.beginPath();
  ctx.moveTo(...a);
  ctx.lineTo(...b);
  ctx.stroke();
  ctx.setLineDash([]);
}

// One exit line, coloured as MudPlay colours it: trap over action over hidden over plain;
// a one-way trap reddens only the trapped room's half.
function drawLink(ctx, l, a, b, tp, details) {
  const trap = l.trap_a || l.trap_b;
  const base = l.action ? C.action : l.hidden ? C.hidden : C.exit;
  if (l.kind === 'stub') {
    const [sx, sy] = STEP[l.dir];
    const end = [a[0] + sx * tp / 2, a[1] + sy * tp / 2];
    const c = trap ? C.trap : base;
    stroke(ctx, c, trap ? 3 : 2, [], a, end);
    if (!details) return;
    if (l.one_way) arrow(ctx, c, a, end, tp, 1.3, 0);
    if (l.spell) wall(ctx, end, l.dir, tp);
    return;
  }
  const bridge = l.kind === 'bridge';
  const plain = bridge && base === C.exit ? C.bridge : base;
  const width = (t) => (bridge ? 1.5 : t ? 3 : 2);
  const dash = bridge ? [4, 3] : [];
  const mid = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
  if (l.trap_a === l.trap_b) stroke(ctx, l.trap_a ? C.trap : plain, width(l.trap_a), dash, a, b);
  else {
    stroke(ctx, l.trap_a ? C.trap : plain, width(l.trap_a), dash, a, mid);
    stroke(ctx, l.trap_b ? C.trap : plain, width(l.trap_b), dash, mid, b);
  }
  if (!details) return;
  if (l.one_way) arrow(ctx, trap ? C.trap : plain, a, b, tp);
  if (l.spell) wall(ctx, mid, l.dir, tp);
}

// A filled arrowhead short of `to`, pointing from → to.
function arrow(ctx, colour, from, to, tp, scale = 1, tipBack) {
  let dx = to[0] - from[0], dy = to[1] - from[1];
  const len = Math.hypot(dx, dy);
  if (len < 1e-3) return;
  dx /= len; dy /= len;
  const head = Math.min(Math.max(tp * 0.2, 4), 10) * scale;
  const back = tipBack ?? Math.max(tp * 0.3, head + 2);
  const tip = [to[0] - dx * back, to[1] - dy * back];
  const px = -dy, py = dx;
  ctx.fillStyle = colour;
  ctx.beginPath();
  ctx.moveTo(...tip);
  ctx.lineTo(tip[0] - dx * head + px * head * 0.6, tip[1] - dy * head + py * head * 0.6);
  ctx.lineTo(tip[0] - dx * head - px * head * 0.6, tip[1] - dy * head - py * head * 0.6);
  ctx.closePath();
  ctx.fill();
}

// A bar across an exit, the height of a room square: a spell fires on the way through.
function wall(ctx, at, dir, tp) {
  const [dx, dy] = STEP[dir], len = Math.hypot(dx, dy);
  const px = -dy / len, py = dx / len, half = tp * 0.45 / 2;
  stroke(ctx, C.wall, 4.5, [], [at[0] - px * half, at[1] - py * half], [at[0] + px * half, at[1] + py * half]);
}

function drawNode(ctx, r, x, y, tp, picked) {
  const size = Math.max(tp * 0.45, 3), nx = x - size / 2, ny = y - size / 2;
  const vertical = r.up && r.down ? C.both : r.up ? C.up : r.down ? C.down : null;
  let colours = C.room, width = 1, verticalFill = false;
  if (picked) { colours = C.picked; width = 2; }
  else if (MAP.show.lair && r.lair) { colours = C.lair; width = 1.5; }
  else if (MAP.show.shop && r.shop) { colours = C.shop; width = 1.5; }
  else if (MAP.show.spell && r.spell) { colours = C.spell; width = 1.5; }
  else if (vertical) { colours = vertical; width = 1.5; verticalFill = true; }
  ctx.fillStyle = colours[0];
  ctx.fillRect(nx, ny, size, size);
  ctx.strokeStyle = colours[1];
  ctx.lineWidth = width;
  ctx.strokeRect(nx, ny, size, size);
  // the stairs still show when another kind took the fill
  if (vertical && !verticalFill) {
    const s = Math.max(size * 0.5, 7), right = nx + size;
    ctx.strokeStyle = C.badgeEdge;
    ctx.lineWidth = 1;
    const tri = (fill, y0, y1) => {
      ctx.fillStyle = fill;
      ctx.beginPath();
      ctx.moveTo(right - s, y0);
      ctx.lineTo(right, y0);
      ctx.lineTo(right, y1);
      ctx.closePath();
      ctx.fill();
      ctx.stroke();
    };
    if (r.up) tri(C.up[0], ny, ny + s);
    if (r.down) tri(C.down[0], ny + size, ny + size - s);
  }
  if (picked) {
    ctx.strokeStyle = C.ring;
    ctx.lineWidth = 2.5;
    ctx.strokeRect(x - tp / 2 + 2, y - tp / 2 + 2, tp - 4, tp - 4);
    const dot = Math.max(tp * 0.22, 4);
    ctx.fillStyle = C.dot;
    ctx.strokeStyle = C.dotEdge;
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    ctx.arc(x, y, dot / 2, 0, Math.PI * 2);
    ctx.fill();
    ctx.stroke();
  }
}

// ------------------------------------------------------------------ jump box

function jumpBox() {
  const input = $('jump'), out = $('jump-results');
  let t, results = [], on = 0;
  const close = () => { out.hidden = true; };
  const open = (i) => {
    const x = results[i];
    if (!x) return;
    const v = x.link;
    if (v.t === 'room') go('rooms', [v.map, v.room]);
    else go(PAGES[v.t], [v.id]);
    input.value = '';
    close();
    input.blur();
  };
  const draw = () => {
    out.innerHTML = results.map((x, i) => `<li class="${i === on ? 'on' : ''}" data-i="${i}"><span>${esc(x.link.name)}</span><span class="kind">${esc(x.kind)} · ${esc(x.hint)}</span></li>`).join('');
    out.hidden = !results.length;
    out.querySelectorAll('li').forEach((li) => li.addEventListener('mousedown', (e) => { e.preventDefault(); open(+li.dataset.i); }));
  };
  input.addEventListener('input', () => {
    clearTimeout(t);
    t = setTimeout(async () => {
      const q = input.value.trim();
      results = q ? await api('search?q=' + encodeURIComponent(q)).catch(() => []) : [];
      on = 0;
      draw();
    }, 150);
  });
  input.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowDown') { on = Math.min(on + 1, results.length - 1); draw(); e.preventDefault(); }
    else if (e.key === 'ArrowUp') { on = Math.max(on - 1, 0); draw(); e.preventDefault(); }
    else if (e.key === 'Enter') { open(on); e.preventDefault(); }
    else if (e.key === 'Escape') { close(); input.blur(); }
  });
  input.addEventListener('blur', () => setTimeout(close, 100));
  document.addEventListener('keydown', (e) => {
    if (e.key === '/' && !/INPUT|SELECT|TEXTAREA/.test(document.activeElement.tagName)) {
      e.preventDefault();
      input.focus();
    }
  });
}

// ------------------------------------------------------------------ start

let shownTab = null;

function render() {
  const r = route();
  const tab = TABS.some((t) => t.key === r.tab) ? r.tab : 'items';
  const from = shownTab;
  shownTab = tab;
  drawTabs(tab);
  $('main').hidden = tab === 'map' || tab === 'settings';
  $('settings').hidden = tab !== 'settings';
  $('mapview').hidden = tab !== 'map';
  if (tab !== 'map' && MAP.zoom) {
    closeMenu();
    clearTimeout(HOVER.timer);
    HOVER.key = null;
    HOVER.inCard = false;
    $('maphover').hidden = true;
  }
  if (tab === 'map') return drawMap(r, from !== 'map');
  if (tab === 'settings') {
    // Reload builds the world again, which says nothing about the settings
    if (from !== 'settings') SETTINGS.draw();
    return;
  }
  drawList(tab, r);
  drawDetail(tab, r);
}

(async () => {
  jumpBox();
  $('reload').addEventListener('click', reload);
  try {
    meta = await api('meta');
  } catch (e) {
    $('detail').innerHTML = `<p class="error">Can't reach smt serve: ${esc(e.message)}</p>`;
    return;
  }
  if (meta.settings) TABS.push({ key: 'settings', label: 'Settings' });
  drawMeta();
  if (!location.hash) history.replaceState(null, '', '#/items');
  window.addEventListener('hashchange', render);
  render();
})();
