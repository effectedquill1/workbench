'use strict';
const $ = (sel) => document.querySelector(sel);
const pick = (sel, fn) => document.querySelectorAll(sel).forEach(fn);
const escapeText = (s) =>
  String(s)
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');
const paths = {
  float: 'M9 3h12v12H9z M15 18v3H3V9h3',
  chart: 'M3 3v18h18 M7 15l4-5 3 3 6-8',
  settings: 'M4 6h8m4 0h4M4 12h3m4 0h9M4 18h10m4 0h2M12 4h4v4h-4zM7 10h4v4H7zM14 16h4v4h-4z',
  desk: 'M3 4h18v16H3zM9 4v16m7-16v16',
  focus: 'M4 9V4h5m6 0h5v5m0 6v5h-5m-6 0H4v-5M9 12h6m-3-3v6',
  map: 'M8 7l8 4M8 17l8-4M8 6a3 3 0 1 1-6 0 3 3 0 1 1 6 0M8 18a3 3 0 1 1-6 0 3 3 0 1 1 6 0M22 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0',
  folder: 'M2 6a2 2 0 0 1 2-2h5l3 3h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2z',
  redmine: 'M2 17a10 10 0 0 1 20 0h-4a6 6 0 0 0-12 0zM12 7v4M5 10l3 3m11-3-3 3',
  search: 'M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0m-2 5 6 6',
  term: 'M4 5l7 7-7 7m9 0h7',
  note: 'M4 8 14 2l5 5-1 11-8 4-6-5z M4 8l7 4-1 10m1-10 8-5',
  external: 'M14 4h6v6m0-6L9 15M10 5H4v15h15v-6',
  branch:
    'M5 15V8M5 15c0-5 14-1 14-7M8 5a3 3 0 1 1-6 0 3 3 0 1 1 6 0M22 5a3 3 0 1 1-6 0 3 3 0 1 1 6 0M8 18a3 3 0 1 1-6 0 3 3 0 1 1 6 0',
  arrow: 'M4 12h15m-6-6 6 6-6 6',
  back: 'M20 12H4m6-6-6 6 6 6',
  right: 'M9 6l6 6-6 6',
  check: 'M4 12l5 5L20 6',
  cloud: 'M7 18a5 5 0 1 1 0-10 6 6 0 0 1 11 2 4 4 0 0 1 0 8z M9 13l2 2 4-5',
  eye: 'M1.5 12C6 3 18 3 22.5 12 18 21 6 21 1.5 12M15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0',
  book: 'M12 6c-4-3-7-2-10-1v14c4-2 7-2 10 0 3-2 6-2 10 0V5c-4-1-7-1-10 1v13',
  expand: 'M14 3h7v7M21 3l-7 7M3 14v7h7m0-7-7 7',
  sync: 'M4 10a8 8 0 0 1 14-4l2 3m0-6v6h-6M20 14a8 8 0 0 1-14 4l-2-3m0 6v-6h6',
  x: 'M6 6l12 12M18 6 6 18',
  edit: 'M4 16 17 3l4 4L8 20l-5 1z M14 6l4 4',
  bell: 'M5 10a7 7 0 0 1 14 0q0 5 2 7H3q2-2 2-7 M10 21h4',
  live: 'M21 12a9 9 0 1 1-9-9v9l6-6',
  wait: 'M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M12 8v5m0 3v.1',
  idle: 'M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M9 12h6',
  keyboard: 'M2 5h20v14H2zM6 9h.5M10 9h.5M14 9h.5M18 9h.5M6 12h.5M10 12h.5M14 12h.5M18 12h.5M8 15h8',
  claude: 'M12 1v22M1 12h22M6.5 2.5l11 19m-15-15 19 11m-19 0 19-11m-15 15 11-19',
  codex: 'M6 4h12l4 8-4 8H6l-4-8zM8 9l3 3-3 3m5 0h3',
  file: 'M5 3h9l5 5v13H5zM14 3v6h5M9 13h6m-6 4h6',
  pc: 'M3 4h18v13H3zM12 17v4m-4 0h8',
  down: 'M12 3v12m-5-5 5 5 5-5M4 15v6h16v-6',
};
const icon = (key, cls = '', size = 17) =>
  '<svg aria-hidden="true" class="' +
  cls +
  '" width="' +
  size +
  '" height="' +
  size +
  '" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="' +
  paths[key] +
  '"/></svg>';
pick('[data-i]', (el) => (el.innerHTML = icon(el.dataset.i)));
const space = '<span class="grow"></span>';
const pressed = (on) => 'aria-pressed="' + !!on + '"';
const projects = ['Campus Portal', 'Inventory', 'Service Desk'];
const slug = (p) => projects[p].toLowerCase().replaceAll(' ', '-');
const agents = ['Claude Code', 'Codex', 'Fish'];
const agentMark = (a) => icon(['claude', 'codex', 'term'][a], ['rose', 'lilac', 'mint'][a], 16);
const cases = [
  [
    1842,
    0,
    'Fix the sign-in redirect',
    0,
    'Working',
    'auth/redirect.py',
    'Keep the destination when a student signs in from an email link.',
    'Reproduce with a private course',
    'Test an expired session',
    'Only accept return paths on this site.',
    'return home_url',
    'return safe_path or home_url',
  ],
  [
    1857,
    0,
    'Translate the profile menu',
    1,
    'Needs you',
    'views/profile.xml',
    'Use the selected language for all profile actions.',
    'Find untranslated labels',
    'Check Turkish menu spacing',
    'Confirm the dotted and dotless i in search.',
    'label="Account"',
    'label="Hesap"',
  ],
  [
    1861,
    0,
    'Keep the course filters',
    2,
    'Idle',
    'courses/filters.py',
    'Preserve the semester while switching departments.',
    'Confirm filter reset',
    'Test empty results',
    'Keep the filtered URL shareable.',
    'term = None',
    'term = query.term',
  ],
  [
    2104,
    1,
    'Correct the stock export',
    1,
    'Working',
    'export/stock.py',
    'Match the CSV quantities with the selected warehouse.',
    'Review two warehouse exports',
    'Try a fractional quantity',
    'Keep the regional decimal format.',
    'qty = item.total',
    'qty = item.at(warehouse)',
  ],
  [
    2110,
    1,
    'Add a barcode shortcut',
    0,
    'Needs you',
    'ui/scanner.js',
    'Return to scanning from the results page.',
    'Find the keyboard listener',
    'Try two scans in a row',
    'Avoid stealing focus from text fields.',
    'scan()',
    'if (!editing) scan()',
  ],
  [
    902,
    2,
    'Group tickets by team',
    2,
    'Idle',
    'views/queue.xml',
    'Separate assigned and unassigned tickets.',
    'Check team permissions',
    'Test an empty queue',
    'Preserve the original ticket order.',
    'group="user"',
    'group="team"',
  ],
].map(([id, p, title, a, status, path, summary, first, last, tip, minus, plus]) => ({
  id,
  p,
  title,
  a,
  status,
  path,
  summary,
  first,
  last,
  tip,
  minus,
  plus,
}));
const memory = new Map(
  cases.map((t) => [
    t.id,
    { agent: t.a, checks: [true, false], text: t.tip, edit: false, kind: 0, logs: [[], [], []] },
  ]),
);
const state = {
  view: 0,
  issue: 0,
  last: [0, 3, 5],
  drawer: false,
  typing: false,
  query: '',
  import: [true, true, false],
  offline: false,
  feedback: '',
  choice: 'Desk',
  priority: 'Terminal control',
};
const issue = () => cases[state.issue];
const memo = () => memory.get(issue().id);
const currentStatus = () => (memo().agent === issue().a ? issue().status : 'Idle');
const mark = (s, n = 15) =>
  s === 'Working'
    ? icon('live', 'mint', n)
    : s === 'Needs you'
      ? icon('wait', 'rose', n)
      : icon('idle', 'muted', n);
const views = ['Desk', 'Focus', 'Map'];
let timer, notice;
function toast(msg) {
  const el = $('#toast');
  el.textContent = msg;
  el.hidden = false;
  clearTimeout(notice);
  notice = setTimeout(() => (el.hidden = true), 3000);
}
function select(i, agent) {
  release();
  dockTerminal();
  state.issue = i;
  state.last[issue().p] = i;
  if (agent !== undefined) memo().agent = agent;
  state.view = 0;
  state.query = '';
  $('#query').value = '';
  render();
}
function changeView(j) {
  const before = state.view;
  release();
  dockTerminal();
  state.view = j;
  state.drawer = false;
  render();
  if (j !== before) revealPanel(j === 2 ? $('#map') : $('#slots'));
}
// Resize only the sample layout. Never resize or send input to another application.
const divider = $('#divider');
const defaults = [63, 68],
  widths = [...defaults];
let split = defaults[0];
function resizeSplit(requested) {
  const w = $('#slots').clientWidth - 13;
  if (w <= 0) return;
  const min = Math.max(38, Math.ceil(33600 / w));
  const max = Math.min(78, Math.floor(100 - 30000 / w));
  split = Math.max(min, Math.min(max, Math.round(requested)));
  widths[state.view] = split;
  for (const [name, val] of Object.entries({ min, max, now: split }))
    divider.setAttribute('aria-value' + name, String(val));
  divider.setAttribute('aria-valuetext', split + '% terminal, ' + (100 - split) + '% notes');
  $('#slots').style.setProperty(
    '--split',
    'minmax(0,' + split + 'fr) 13px minmax(0,' + (100 - split) + 'fr)',
  );
}
divider.onpointerdown = (e) => {
  if (e.button || !e.isPrimary) return;
  divider.setPointerCapture(e.pointerId);
  divider.classList.add('moving');
};
divider.onpointermove = (e) => {
  if (!divider.hasPointerCapture(e.pointerId)) return;
  const box = $('#slots').getBoundingClientRect();
  resizeSplit((100 * (e.clientX - box.left - 6.5)) / (box.width - 13));
};
divider.onlostpointercapture = () => divider.classList.remove('moving');
divider.ondblclick = () => resizeSplit(defaults[state.view]);
divider.onkeydown = (e) => {
  const amount = e.shiftKey ? 8 : 2;
  const request = {
    ArrowLeft: split - amount,
    ArrowRight: split + amount,
    Home: 0,
    End: 100,
    Enter: defaults[state.view],
  }[e.key];
  if (request !== undefined) {
    e.preventDefault();
    resizeSplit(request);
  }
};
function refreshSplit() {
  const enabled =
    !document.body.classList.contains('detached') &&
    window.innerWidth > 940 &&
    state.view !== 2 &&
    !$('#notes').hidden;
  divider.hidden = !enabled;
  if (enabled) resizeSplit(widths[state.view]);
}
window.addEventListener('resize', refreshSplit);

function chooseIssue(i, agent) {
  select(i, agent);
  const target = window.innerWidth <= 940 ? $('#main') : $('[data-case="' + i + '"]') || $('#main');
  target.focus();
}
function resetQuery() {
  state.query = '';
  $('#query').value = '';
  rail();
  $('#query').focus();
}
$('#query').onkeydown = (e) => {
  if (e.isComposing) return;
  if (e.key === 'Escape') {
    e.preventDefault();
    resetQuery();
    return;
  }
  if (!['Enter', 'ArrowDown', 'ArrowUp'].includes(e.key)) return;
  const options = [...document.querySelectorAll('#railBody .ticket')];
  if (!options.length) return;
  e.preventDefault();
  if (e.key === 'Enter') options[0].click();
  else options[e.key === 'ArrowDown' ? 0 : options.length - 1].focus();
};
$('#railBody').onkeydown = (e) => {
  if (e.key === 'Escape') {
    e.preventDefault();
    resetQuery();
    return;
  }
  if (!['ArrowDown', 'ArrowUp'].includes(e.key)) return;
  const buttons = [...document.querySelectorAll('#railBody button')];
  const i = buttons.indexOf(e.target);
  if (i < 0) return;
  e.preventDefault();
  (buttons[i + (e.key === 'ArrowDown' ? 1 : -1)] || $('#query')).focus();
};
function exportNote() {
  const t = issue(),
    m = memo();
  const lines = m.kind
    ? [
        '# ' + t.title,
        '',
        'Redmine #' + t.id,
        'Project · ' + projects[t.p],
        'Status · ' + redmineStatus(t),
      ]
    : [
        '# ' + t.title,
        '',
        t.summary,
        '',
        '## Test checklist',
        ...[t.first, t.last].map((v, j) => '- [' + (m.checks[j] ? 'x' : ' ') + '] ' + v),
        '',
        '## Working notes',
        m.text,
      ];
  const a = document.createElement('a');
  a.href = URL.createObjectURL(new Blob([lines.join('\n') + '\n'], { type: 'text/markdown' }));
  a.download = (m.kind ? 'redmine-' : 'note-') + t.id + '.md';
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
  toast('Markdown export requested. Your vault stays untouched.');
}
$('#exportNote').onclick = exportNote;

const session = (t) => {
  const a = memory.get(t.id).agent;
  return { a, status: a === t.a ? t.status : 'Idle' };
};
issueFilterBar($('#railFilters'), rail);
function rail() {
  const q = state.query.trim().toLowerCase(),
    same = (...s) => s.join(' ').toLowerCase().includes(q);
  const p = issue().p;
  const folders = projects
    .map((name, j) =>
      !same(name)
        ? ''
        : '<button data-p="' +
          j +
          '" ' +
          pressed(j === p) +
          '>' +
          icon('folder') +
          name +
          space +
          '<span class="count">' +
          cases.filter((c) => c.p === j && issueMatches(c)).length +
          '</span></button>',
    )
    .join('');
  const rows = cases
    .map((t, i) => {
      if (!issueMatches(t)) return '';
      if (q ? !same(t.title, projects[t.p], '#' + t.id, session(t).status) : t.p !== p) return '';
      const { status } = session(t);
      return (
        '<button data-case="' +
        i +
        '" class="ticket" ' +
        pressed(i === state.issue) +
        '><span><small class="row">#' +
        t.id +
        space +
        mark(status, 13) +
        '<span>' +
        status +
        '</span></small>' +
        t.title +
        (q ? '<span class="matchProject">' + projects[t.p] + '</span>' : '') +
        '</span></button>'
      );
    })
    .join('');
  $('#railBody').innerHTML =
    (folders ? '<div class="group">Projects</div><div class="railSet">' + folders + '</div>' : '') +
    '<div class="group">' +
    (q ? 'Search results' : 'Issues') +
    '</div><div class="railSet">' +
    (rows ||
      '<div class="empty">' +
        icon('search', 'muted', 24) +
        '<strong>No matching issues</strong><small>Try a project or issue number.</small><button id="clearQuery">Clear search</button></div>') +
    '</div>';
  if (!rows)
    $('#clearQuery').onclick = () => {
      clearIssueFilter();
      resetQuery();
    };
  const n = document.querySelectorAll('.ticket').length;
  $('#searchStatus').textContent = n + ' issue' + (n === 1 ? '' : 's') + (q ? ' found' : '');
  pick(
    '[data-p]',
    (b) =>
      (b.onclick = () => {
        const target = state.last[b.dataset.p];
        const first = cases.findIndex((t) => t.p === +b.dataset.p && issueMatches(t));
        select(issueMatches(cases[target]) || first < 0 ? target : first);
        $('[data-p="' + b.dataset.p + '"]').focus();
      }),
  );
  pick('[data-case]', (b) => (b.onclick = () => chooseIssue(+b.dataset.case)));
}
function render() {
  const t = issue(),
    m = memo(),
    v = state.view;
  document.body.className =
    ['desk', 'focus', 'map'][v] +
    ($('.terminal').classList.contains('floating') ? ' detached' : '') +
    (state.drawer ? ' drawer' : '');
  const waiting = cases.filter((c) => session(c).status === 'Needs you').length;
  if (!$('#nav').children.length) {
    $('#nav').innerHTML = views
      .map(
        (name, j) =>
          '<button>' +
          icon(name.toLowerCase()) +
          (j === 2 ? 'Agent map<span id="waitingCount"></span>' : name) +
          '</button>',
      )
      .join('');
    pick('#nav button', (b, j) => (b.onclick = () => changeView(j)));
  }
  pick('#nav button', (b, j) => b.setAttribute('aria-pressed', String(j === v)));
  $('#waitingCount').textContent = waiting;
  $('#waitingCount').setAttribute('aria-label', waiting + ' need attention');
  $('.machines').hidden = v !== 2;
  $('#slots').hidden = v === 2;
  $('#map').hidden = v !== 2;
  $('#noteToggle').hidden = v !== 1 || state.drawer;
  $('#hideNotes').hidden = v !== 1;
  $('#notes').hidden = v === 1 && !state.drawer;
  refreshSplit();
  $('#expand').title = v === 1 ? 'Return to Desk' : 'Focus view';
  $('#expand').setAttribute('aria-label', $('#expand').title);
  $('#expand').innerHTML = icon(v === 1 ? 'desk' : 'expand');
  rail();
  const summary =
    waiting > 2
      ? waiting + ' sessions need you'
      : waiting === 0
        ? 'No sessions need you'
        : waiting === 1
          ? 'One session needs you'
          : 'Two sessions need you';
  $('#issueHeader').innerHTML =
    v === 2
      ? '<div class="row crumb">' + icon('map') + 'Herdr · Sample sessions</div><h1>' + summary + '</h1>'
      : '<div class="row crumb">' +
        projects[t.p] +
        ' <span class="muted">/</span> <span class="mono">#' +
        t.id +
        '</span></div><h1>' +
        t.title +
        '</h1>';
  $('#status').innerHTML =
    icon('term') +
    '#' +
    t.id +
    '<span class="sep">/</span>' +
    agents[m.agent] +
    '<span class="contextFile"> · ' +
    t.id +
    '.md</span>';
  if (v === 2) {
    graph();
    return;
  }
  disconnectOrbit?.();
  $('#paneLabel').innerHTML = icon('branch', '', 14) + '<span>~/Projects/' + slug(t.p) + '</span>';
  if (!$('#sessions').children.length) {
    $('#sessions').innerHTML = agents.map((a) => '<button></button>').join('');
    pick(
      '#sessions button',
      (b, j) =>
        (b.onclick = () => {
          release();
          memo().agent = j;
          render();
          revealPanel($('#transcript'));
        }),
    );
  }
  pick('#sessions button', (b, j) => {
    b.setAttribute('aria-pressed', String(j === m.agent));
    b.innerHTML = agentMark(j) + agents[j];
  });
  transcript();
  controls();
  notes();
}

$('#query').oninput = (e) => {
  state.query = e.target.value;
  rail();
};
$('#back').onclick = () => {
  changeView(0);
  $('#nav button').focus();
};
$('#expand').onclick = () => changeView(state.view === 1 ? 0 : 1);
$('#noteToggle').onclick = () => {
  release();
  state.drawer = true;
  render();
  $('#hideNotes').focus();
};
$('#hideNotes').onclick = () => {
  release();
  state.drawer = false;
  render();
  $('#noteToggle').focus();
};
function transcript() {
  const t = issue(),
    m = memo(),
    a = m.agent,
    live = currentStatus();
  const file = '<span class="lilac">' + t.path + '</span>';
  const title =
    '<p class="row">' +
    agentMark(a) +
    '<b>' +
    agents[a] +
    '</b><span class="muted">·</span><span class="mint">~/Projects/' +
    slug(t.p) +
    '</span></p>';
  const cmd = '<span class="mint">❯</span> ';
  const diff =
    '<div class="diff"><div class="codehead">  ↳ ' +
    t.path +
    '    <span class="mint">+1</span>  <span class="rose">−1</span></div><div class="del">−  ' +
    t.minus +
    '</div><div class="add">+  ' +
    t.plus +
    '</div></div>';
  const body =
    a === 2
      ? '<p>' +
        cmd +
        'git status --short --branch<br>## main...origin/main<br><span class="rose"> M</span> ' +
        t.path +
        '</p><p>' +
        cmd +
        'git diff</p>' +
        diff +
        '<p>' +
        cmd +
        '<span class="muted">▏</span></p>'
      : '<p class="question">❯ ' +
        (a ? 'Review the changes for' : 'Work on') +
        ' #' +
        t.id +
        ' · ' +
        t.title +
        '</p>' +
        '<p><span class="mint">●</span> Read ' +
        file +
        '<br><span class="muted">  └ ' +
        t.first +
        '</span></p>' +
        '<p><span class="mint">●</span> ' +
        (a ? 'Reviewed the proposed change' : 'Prepared a one-line change') +
        '</p>' +
        diff +
        (live === 'Working'
          ? '<p><span class="mint">◉</span> Running regression tests…<br><span class="muted">  └ ' +
            t.last +
            '</span></p>'
          : live === 'Needs you'
            ? '<p class="rose">◆ Waiting for your review</p><p>Should I add a test for this case before applying the patch?</p>'
            : '<p><span class="mint">✓</span> Review complete. ' + t.tip + '</p>');
  $('#transcript').innerHTML =
    title + body + m.logs[a].map((line) => '<p class="muted">› ' + escapeText(line) + '</p>').join('');
  $('#transcript').scrollTop = m.logs[a].length ? $('#transcript').scrollHeight : 0;
}
function controls() {
  const area = $('#inputArea'),
    s = currentStatus();
  $('.terminal').classList.toggle('typing', state.typing);
  $('#liveState').innerHTML = mark(s, 14) + s;
  if (!state.typing) {
    area.innerHTML =
      '<div class="row control">' +
      icon('eye', 'mint') +
      '<span>Read only</span><span class="subtle contextHelp">· Input off</span>' +
      space +
      '<button id="take">' +
      icon('keyboard') +
      'Take control</button></div>';
    $('#take').onclick = () => {
      state.typing = true;
      controls();
    };
    return;
  }
  area.innerHTML =
    '<div class="help">Local echo · ' +
    agents[memo().agent] +
    ' #' +
    issue().id +
    ' · Shift+Esc releases</div><div class="row control">' +
    icon('term') +
    '<input id="echo" aria-label="Local echo only" placeholder="Type sample text · nothing runs" autocomplete="off" maxlength="140" spellcheck="false"><button id="release">Release</button></div>';
  const e = $('#echo');
  e.focus();
  bump();
  e.oninput = bump;
  e.onkeydown = (ev) => {
    bump();
    if (ev.key === 'Enter' && !ev.isComposing) {
      ev.preventDefault();
      if (e.value.trim()) {
        const lines = memo().logs[memo().agent];
        lines.push(e.value);
        if (lines.length > 12) lines.shift();
        e.value = '';
        transcript();
      }
    }
  };
  $('#release').onpointerdown = (e) => e.preventDefault();
  $('#release').onclick = () => release('Read only');
  const leave = (event) => {
    if (state.typing && !area.contains(event.relatedTarget)) release();
  };
  e.onblur = leave;
  $('#release').onblur = leave;
}
function bump() {
  clearTimeout(timer);
  timer = setTimeout(() => release('Control released after 60 seconds of inactivity'), 60000);
}
function release(msg) {
  if (!state.typing) return;
  state.typing = false;
  clearTimeout(timer);
  controls();
  if (msg) {
    $('#take').focus();
    toast(msg);
  }
}
window.addEventListener('blur', () => release());
document.addEventListener('visibilitychange', () => {
  if (document.hidden) release();
});
$('#transcript').onkeydown = (e) => {
  if (e.key.length === 1 && !e.metaKey && !e.ctrlKey && !e.altKey) {
    e.preventDefault();
    toast('Read only. Choose Take control to type in this sample pane.');
  }
};
function notes() {
  const t = issue(),
    m = memo(),
    edit = m.edit && m.kind === 0;
  if (!$('#noteTypes').childElementCount)
    $('#noteTypes').innerHTML = ['My note', 'Redmine summary']
      .map((v, j) => '<button ' + pressed(j === m.kind) + '>' + v + '</button>')
      .join('');
  pick('#noteTypes button', (b, j) => {
    b.setAttribute('aria-pressed', String(m.kind === j));
    b.onclick = () => {
      m.kind = j;
      notes();
    };
  });
  $('#edit').hidden = m.kind === 1;
  $('#edit').innerHTML = edit ? icon('check') + 'Done' : icon('edit') + 'Edit';
  $('#edit').onclick = () => {
    m.edit = !m.edit;
    notes();
    if (m.edit) $('#editor').focus();
  };
  const area = $('#noteBody');
  area.classList.toggle('editing', edit);
  const path =
    '<div class="row mono lilac" style="font-size:12px">' +
    icon('file', '', 15) +
    (m.kind ? 'Generated' : 'Notes') +
    '/Issues/' +
    t.id +
    '.md</div>';
  const heading = '<h2>' + t.title + '</h2>';
  if (m.kind === 1) {
    area.innerHTML =
      path +
      heading +
      '<p>Project · ' +
      projects[t.p] +
      '<br>Issue · #' +
      t.id +
      '<br>Status · ' +
      redmineDetails(t) +
      '<br>Last sync · sample snapshot</p><h3>Generated file</h3><blockquote>The sync service owns this summary. Your edits belong in My note.</blockquote><h3>Source</h3><p class="lilac mono">Redmine / issues / ' +
      t.id +
      '</p>';
  } else if (edit) {
    area.innerHTML =
      path +
      '<label for="editor">Working notes · Markdown</label><textarea spellcheck="false" id="editor" placeholder="Add your own notes"></textarea><small>Draft stays with #' +
      t.id +
      ' until reload.</small>';
    $('#editor').value = m.text;
    $('#editor').oninput = (e) => (m.text = e.target.value);
  } else {
    area.innerHTML =
      path +
      heading +
      '<p>' +
      t.summary +
      '</p><h3 class="row">Test checklist<span class="grow"></span><small id="checkCount"></small></h3><progress id="progress" max="2" aria-label="Test checklist progress"></progress>' +
      [t.first, t.last]
        .map(
          (line, j) =>
            '<label><input type="checkbox" ' +
            (m.checks[j] ? 'checked' : '') +
            '><span class="task">' +
            line +
            '</span></label>',
        )
        .join('') +
      '<h3>Working notes</h3><blockquote style="white-space:pre-wrap">' +
      (escapeText(m.text) || 'Choose Edit to add a note.') +
      '</blockquote>';
    pick(
      '#noteBody input',
      (b, j) =>
        (b.onchange = () => {
          m.checks[j] = b.checked;
          progress();
        }),
    );
  }
  function progress() {
    if (!$('#progress')) return;
    const done = m.checks.filter(Boolean).length;
    $('#progress').value = done;
    $('#checkCount').textContent = done + ' / ' + m.checks.length;
  }
  progress();
  area.scrollTop = 0;
  $('#noteStatus').textContent = m.kind ? 'Read only' : 'Draft in memory';
}
function openSession(i, withNote = false) {
  state.issue = i;
  state.last[issue().p] = i;
  $('#query').value = '';
  state.query = '';
  clearIssueFilter();
  changeView(1);
  if (withNote) {
    memo().kind = 0;
    $('#noteToggle').click();
    $('#notes').scrollIntoView({ block: 'nearest' });
  } else $('#expand').focus({ preventScroll: true });
}
let disconnectOrbit;
function graph() {
  const priority = ['Needs you', 'Working', 'Idle'];
  const items = cases
    .map((t, i) => ({ ...t, ...session(t), i }))
    .sort((a, b) => priority.indexOf(a.status) - priority.indexOf(b.status));
  const node = (c) =>
    '<button class="node" ' +
    pressed(state.issue === c.i) +
    ' data-link="' +
    c.i +
    '" title="Open ' +
    c.title +
    ' in Focus"><span class="from"><small>#' +
    c.id +
    '<span class="nodeStatus">' +
    mark(c.status, 13) +
    c.status +
    '</span></small><b>' +
    c.title +
    '</b></span><span class="wire" aria-hidden="true"></span><span class="to">' +
    agentMark(c.a) +
    agents[c.a] +
    '</span><span class="wire" aria-hidden="true"></span><span class="noteLink">' +
    icon('file', '', 15) +
    c.id +
    '.md</span><span class="openFocus"><span>Open in Focus</span>' +
    icon('arrow', '', 15) +
    '</span></button>';
  $('#network').innerHTML = projects
    .map((name, p) => {
      const list = items.filter((c) => c.p === p);
      return (
        '<section class="lane"><h3>' +
        icon('folder', 'muted', 17) +
        name +
        '<small>' +
        list.length +
        '</small></h3>' +
        list.map(node).join('') +
        '</section>'
      );
    })
    .join('');
  $('#agentList').innerHTML = priority
    .map((s) => {
      const list = items.filter((t) => t.status === s);
      if (!list.length) return '';
      return (
        '<div class="group">' +
        mark(s) +
        s +
        ' · ' +
        list.length +
        '</div>' +
        list
          .map(
            (t) =>
              '<button data-link="' +
              t.i +
              '"><span>' +
              t.title +
              '<small>' +
              agents[t.a] +
              ' · #' +
              t.id +
              '</small></span>' +
              icon('right', 'muted', 14) +
              '</button>',
          )
          .join('')
      );
    })
    .join('');
  disconnectOrbit?.();
  disconnectOrbit = setupOrbit(items);
  function trace(i) {
    pick('[data-link]', (b) => b.classList.toggle('traced', b.dataset.link === i));
  }
  pick('[data-link]', (b) => {
    const i = +b.dataset.link;
    b.dataset.status = session(cases[i]).status;
    b.onpointerenter = b.onfocus = () => trace(b.dataset.link);
    b.onpointerleave = b.onblur = () => trace('');
    if (!b.classList.contains('orb')) b.onclick = () => openSession(i);
  });
}

document.addEventListener('keydown', () => document.documentElement.classList.add('keys'), true);
document.addEventListener('pointerdown', () => document.documentElement.classList.remove('keys'), true);
const phases = [
  [
    'Review Desk, Focus and Map',
    'Choose the default view, test switching issues and review keyboard control using sample data.',
    'Now · native Desk and three clickable views',
  ],
  [
    'Connect a live pane and note',
    'Stream one real Herdr pane into VTE and show one Markdown file alongside it. Watch for external changes.',
    'Pass when closing the app leaves the session alive and its size unchanged.',
  ],
  [
    'Control a test shell',
    'Route keys only to an explicitly selected test shell. Release on blur, idle, disconnect or a view change.',
    'Pass when Turkish text, paste, resize, shortcuts and reconnect work without replaying input.',
  ],
  [
    'Sync Redmine and edit notes',
    'Preview selected projects. Export generated summaries on a systemd user timer. Check for concurrent edits before saving personal notes.',
    'Pass when a second import changes zero files and offline sync preserves local work.',
  ],
  [
    'Launch agents and verify activity',
    'Launch Claude Code, Codex or Fish in a mapped repository. Verify working, blocked, idle and unknown states.',
    'Pass when status matches Herdr, and no switching or approval happens automatically.',
  ],
  [
    'Navigate the live map',
    'Build the graph from verified links. Select a session to restore its issue and personal note.',
    'Pass when a restarted or moved pane never sends you to a different agent.',
  ],
];
const modal = $('#modal');
function openReview(j = 0) {
  release();
  modal.className = '';
  $('#modalHeading').textContent = 'Design review';
  $('#modalNav').hidden = false;
  $('#modalNav').innerHTML = ['Build phases', 'Design pattern', 'Feedback']
    .map((s, i) => '<button ' + pressed(i === j) + '>' + s + '</button>')
    .join('');
  pick('#modalNav button', (b, i) => (b.onclick = () => openReview(i)));
  const el = $('#modalBody');
  el.scrollTop = 0;
  if (j === 0)
    el.innerHTML =
      '<p>Development roadmap. This preview covers the design phase. The review uses invented projects and sessions.</p>' +
      phases
        .map(
          ([title, description, test], i) =>
            '<div class="phase"><span class="index">0' +
            (i + 1) +
            '</span><div><h3>' +
            title +
            '</h3><p>' +
            description +
            '</p><small class="' +
            (i === 0 ? 'mint' : '') +
            '">' +
            test +
            '</small></div></div>',
        )
        .join('');
  if (j === 1)
    el.innerHTML =
      '<h3>One issue, three views</h3><p>Desk shows the whole task. Focus gives the terminal more room. Map lets you jump to another session. The footer keeps the selected issue, agent and file in view.</p><article><h3 class="row mint">' +
      icon('eye') +
      'Observe by default</h3><p>Opening a pane never sends keys. Select Take control to try a local echo. Nothing is sent to a shell.</p></article><article style="border-color:#ffbd7777"><h3 class="row" style="color:var(--amber)">' +
      icon('keyboard') +
      'Amber means typing</h3><p>Release with Shift+Esc, the Release button or by leaving the terminal. Control expires after one minute of inactivity. There is no input queue.</p></article><article><h3 class="row lilac">' +
      icon('note') +
      'Separate your notes from imports</h3><p>My note is editable. The Redmine summary is generated and read only. Sync never owns your working notes.</p></article><h3>Under the hood</h3><p>One state model controls all views. Connectors for Herdr, the vault and Redmine can use fixtures or real data. A separate background service would run sync after you close the desktop window.</p>';
  if (j === 2) feedback();
  if (!modal.open) modal.showModal();
  else $('#modalNav button[aria-pressed=true]').focus();
}
function feedback() {
  const options = (arr, key) =>
    '<div class="options">' +
    arr
      .map(
        (x) =>
          '<label><input type="radio" name="' +
          key +
          '" value="' +
          x +
          '" ' +
          (state[key] === x ? 'checked' : '') +
          '>' +
          x +
          '</label>',
      )
      .join('') +
    '</div>';
  $('#modalBody').innerHTML =
    '<p>Try the views first. Save your choices as a local file or copy them into chat. Nothing is sent automatically.</p><div class="line"><h3>Which view should open first?</h3>' +
    options(views, 'choice') +
    '</div><div class="line"><h3>What should we prioritize?</h3>' +
    options(['Terminal control', 'Notes and sync', 'Agent map'], 'priority') +
    '</div><div class="line"><label for="feedback">What would you keep or change?</label><textarea id="feedback" placeholder="For example, I want the note on the left…"></textarea></div><div class="row end"><button id="copy">Copy feedback</button><button class="primary" id="save">' +
    icon('down') +
    'Save review</button></div><p id="saved" role="status"></p>';
  pick('#modalBody input', (b) => (b.onchange = () => (state[b.name] = b.value)));
  $('#feedback').value = state.feedback;
  $('#feedback').oninput = (e) => (state.feedback = e.target.value);
  const summary = () =>
    [
      '# Workbench design review',
      '',
      'Open ' + state.choice + ' by default.',
      'Prioritize ' + state.priority.toLowerCase() + '.',
      '',
      state.feedback,
    ].join('\n');
  $('#copy').onclick = async () => {
    try {
      await navigator.clipboard.writeText(summary());
      $('#saved').textContent = 'Copied to your clipboard.';
    } catch {
      const area = document.createElement('textarea');
      area.value = summary();
      $('#saved').replaceChildren(area);
      area.select();
      document.execCommand('copy');
    }
  };
  $('#save').onclick = () => {
    const a = document.createElement('a');
    a.href = URL.createObjectURL(new Blob([summary()], { type: 'text/markdown' }));
    a.download = 'workbench-feedback.md';
    a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 1000);
    $('#saved').textContent = 'Download requested. Your review stays local.';
  };
}
function syncPreview() {
  release();
  modal.className = 'syncView';
  $('#modalHeading').textContent = 'Redmine sync preview';
  $('#modalNav').hidden = true;
  $('#modalBody').innerHTML =
    '<p>Example import into the Obsidian vault. Select projects to see which files the background service would create. This preview never connects to a server.</p><div id="syncFilters"></div>' +
    projects
      .map(
        (name, j) =>
          '<div class="line"><label class="row"><input class="import" type="checkbox" ' +
          (state.import[j] ? 'checked' : '') +
          '>' +
          name +
          space +
          '<small class="syncCount"></small></label></div>',
      )
      .join('') +
    '<article id="dryRun"></article><div class="row"><label class="row"><input id="offline" type="checkbox" ' +
    (state.offline ? 'checked' : '') +
    '>Simulate offline</label>' +
    space +
    '<button class="primary" id="syncDone">Done</button></div>';
  if (!modal.open) modal.showModal();
  function update() {
    pick('.syncCount', (el, j) => {
      const count = cases.filter((t) => t.p === j && syncMatches(t)).length;
      el.textContent = count + ' issue' + (count === 1 ? '' : 's');
    });
    const included = projects.filter((_, i) => state.import[i]),
      issues = cases.filter((t) => state.import[t.p] && syncMatches(t)),
      n = included.length;
    const list = n
      ? [
          'Index.md',
          ...projects
            .map((_, i) => (state.import[i] ? 'Projects/' + (42 + i) + '.md' : ''))
            .filter(Boolean),
          ...issues.map((t) => 'Issues/' + t.id + '.md'),
        ].join('\n')
      : '';
    $('#dryRun').innerHTML = state.offline
      ? '<h3 class="rose">Server unavailable</h3><p>Keep the last successful snapshot. No files change. The timer would try again in five minutes.</p>'
      : '<h3 class="mint">' +
        (n ? 1 + n + issues.length : 0) +
        ' generated files · 0 personal notes changed</h3><p>Redmine/work/Generated/</p><span class="code">' +
        (list || 'Choose a project to preview the import.') +
        '</span>';
  }
  issueSyncFilter($('#syncFilters'), update);
  pick(
    '.import',
    (b, j) =>
      (b.onchange = () => {
        state.import[j] = b.checked;
        update();
      }),
  );
  $('#offline').onchange = (e) => {
    state.offline = e.target.checked;
    update();
  };
  $('#syncDone').onclick = () => modal.close();
  update();
}
$('#previewSync').onclick = $('#syncBtn').onclick = syncPreview;
$('#reviewBtn').onclick = $('#phasesBtn').onclick = () => openReview();
function showTool(kind, heading, build) {
  release();
  modal.className = kind;
  $('#modalNav').hidden = true;
  $('#modalHeading').textContent = heading;
  $('#modalBody').replaceChildren();
  build($('#modalBody'));
  $('#modalBody').scrollTop = 0;
  modal.showModal();
}
$('#usageBtn').onclick = () => showTool('usageView', 'Usage', window.showUsage);
$('#settingsBtn').onclick = () => showTool('settingsView', 'Appearance', showAppearance);
$('#close').onclick = () => modal.close();
modal.addEventListener('click', (e) => {
  const r = modal.getBoundingClientRect();
  if (
    e.target === modal &&
    (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom)
  )
    modal.close();
});
document.addEventListener('keydown', (e) => {
  const group = e.target.closest('#nav,#sessions,#noteTypes,#modalNav');
  if (group && ['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(e.key)) {
    const buttons = [...group.querySelectorAll('button')];
    const n = buttons.length;
    const i = buttons.indexOf(e.target);
    const next =
      e.key === 'Home' ? 0 : e.key === 'End' ? n - 1 : (i + (e.key === 'ArrowRight' ? 1 : n - 1)) % n;
    e.preventDefault();
    buttons[next].focus();
    buttons[next].click();
    return;
  }
  if (modal.open) return;
  if (e.shiftKey && e.key === 'Escape' && state.typing) {
    e.preventDefault();
    release('Read only');
    return;
  }
  if (
    e.key === '/' &&
    !state.typing &&
    state.view === 0 &&
    !e.ctrlKey &&
    !e.altKey &&
    !e.metaKey &&
    !e.target.matches('textarea,input,#transcript')
  ) {
    e.preventDefault();
    $('#query').focus();
  }
});
setupTerminalWindow();
if (location.hash === '#focus') state.view = 1;
if (location.hash === '#map') state.view = 2;
render();
if (location.hash === '#phases') openReview();
if (location.hash === '#pattern') openReview(1);
