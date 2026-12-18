// A project stays in the same DOM node when moving between the ring and its tree.
function setupOrbit(items) {
  const stage = $('#orbit');
  const ns = 'http://www.w3.org/2000/svg';
  const projectsAt = [
    [31, 32],
    [69, 32],
    [50, 76],
  ];
  const satellitesAt = [
    [15, 13],
    [12, 42],
    [21, 68],
    [85, 13],
    [88, 45],
    [71, 86],
  ];
  const colors = ['#abc9ff', '#ffcb92', '#8ce0cb'];
  let project = null;
  let previousSize = '';
  const buttons = new Map();
  const svg = document.createElementNS(ns, 'svg');
  svg.setAttribute('aria-hidden', 'true');
  stage.replaceChildren(svg);
  const label = document.createElement('div');
  label.className = 'orbitHint';
  stage.append(label);
  const overview = $('#overview');
  const list = $('#listMode');
  const folder = $('#projectTrail');

  function add(id, cls, html, action, description) {
    const b = document.createElement('button');
    b.className = 'orb ' + cls;
    b.dataset.orb = id;
    b.innerHTML = html;
    b.setAttribute('aria-label', description);
    b.title = description;
    b.onclick = action;
    buttons.set(id, b);
    stage.append(b);
    return b;
  }
  add(
    'hub',
    'orbitCenter',
    icon('map', '', 25) + '<b>6 sessions</b>',
    () => switchMode(true),
    'Show all sessions as a list',
  );
  projects.forEach((name, p) => {
    const entries = items.filter((t) => t.p === p);
    const count = entries.length;
    const b = add(
      'p' + p,
      'orbitProject',
      icon('folder', '', 16) +
        '<span>' +
        name +
        '<small>' +
        count +
        ' session' +
        (count === 1 ? '' : 's') +
        '</small></span>',
      () => choose(project === p ? null : p),
      'Open ' + name + ' tree',
    );
    b.style.setProperty('--project', colors[p]);
    entries
      .sort((a, b) => a.i - b.i)
      .forEach((c) => {
        const description = agents[c.a] + ' · #' + c.id + ' · ' + c.status;
        const el = add(
          's' + c.i,
          'orbitSession',
          '<span class="agentLine">' +
            agentMark(c.a) +
            agents[c.a] +
            '</span><small>' +
            mark(c.status, 13) +
            ' #' +
            c.id +
            '</small>',
          () => openSession(c.i, false),
          'Open ' + description + ' in Focus',
        );
        el.dataset.link = c.i;
        el.dataset.status = c.status;
        const issueNode = add(
          'i' + c.i,
          'orbitIssue',
          '<small>' +
            mark(c.status, 13) +
            ' #' +
            c.id +
            ' · ' +
            c.status +
            '</small><b>' +
            c.title +
            '</b>',
          () => openSession(c.i, false),
          'Open ' + c.title + ' in Focus',
        );
        issueNode.dataset.link = c.i;
        const note = add(
          'n' + c.i,
          'orbitNote',
          icon('file', '', 15) + c.id + '.md',
          () => openSession(c.i, true),
          'Open note for ' + c.title,
        );
        note.dataset.link = c.i;
      });
  });
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  const motion = () => !reduced.matches && !document.documentElement.classList.contains('keys');
  function choose(p) {
    const prev = project;
    project = p;
    folder.hidden = p === null;
    folder.textContent = p === null ? '' : ' / ' + projects[p];
    layout(motion());
    const target = buttons.get('p' + (p ?? prev));
    if (target) target.focus({ preventScroll: true });
  }
  function switchMode(asList) {
    stage.hidden = asList;
    $('#network').hidden = !asList;
    overview.setAttribute('aria-pressed', String(!asList));
    list.setAttribute('aria-pressed', String(asList));
    folder.hidden = asList || project === null;
    if (!asList) choose(null);
    if (asList) list.focus({ preventScroll: true });
  }
  list.onclick = () => switchMode(true);
  overview.onclick = () => switchMode(false);
  stage.onkeydown = (e) => {
    if (e.key === 'Escape' && project !== null) {
      e.preventDefault();
      choose(null);
    }
  };
  function layout(animate = false) {
    const w = stage.clientWidth,
      h = stage.clientHeight;
    if (!w || !h) return;
    previousSize = w + 'x' + h;
    const compact = w < 535;
    const tree = project !== null;
    stage.classList.toggle('tree', tree);
    const xy = ([x, y]) => [(x * w) / 100, (y * h) / 100];
    const hub = xy([50, 49]);
    const positions = new Map();
    let art = '';
    const place = (id, point) => {
      const b = buttons.get(id);
      const [x, y] = xy(point);
      const clamp = (v, dim, size) => Math.max(size / 2 + 4, Math.min(v, dim - size / 2 - 4));
      const center = [clamp(x, w, b.offsetWidth), clamp(y, h, b.offsetHeight)];
      positions.set(id, center);
      return center;
    };
    const curve = ([x, y], [a, b], color, vertical = false) => {
      const mid = (y + b) / 2;
      const ctrl = vertical ? [x, mid, a, mid] : [(x + a) / 2, y, (x + a) / 2, b];
      art +=
        '<path d="M' +
        x +
        ',' +
        y +
        ' C' +
        ctrl.join(' ') +
        ' ' +
        a +
        ',' +
        b +
        '" stroke="' +
        color +
        '" opacity=".75"/>';
    };
    const group = items.filter((t) => t.p === project).sort((a, b) => a.i - b.i);
    if (!tree) {
      label.textContent = 'Select a project to explore its branches';
      const [cx, cy] = place('hub', [50, 49]);
      const radius = Math.min(w * 0.39, h * 0.416);
      art += '<g transform="translate(' + cx + ',' + cy + ')" stroke="#f5ecff">';
      for (const r of [0.33, 0.59, 0.66, 0.95, 1])
        art +=
          '<circle r="' +
          r * radius +
          '" opacity=".21" stroke-width=".85" ' +
          (r === 0.95 || r === 0.59 ? 'stroke-dasharray="2 5"' : '') +
          '/>';
      for (let n = 0; n < 144; n++) {
        const a = (n * Math.PI) / 72,
          rx = Math.cos(a) * radius,
          ry = Math.sin(a) * radius;
        const scale = n % 6 === 0 ? 1.04 : 1.016;
        art +=
          '<path opacity="' +
          (n % 6 === 0 ? 0.52 : 0.23) +
          '" d="M' +
          rx +
          ',' +
          ry +
          ' L' +
          rx * scale +
          ',' +
          ry * scale +
          '"/>';
      }
      art += '</g>';
      const loc = compact
        ? [
            [24, 32],
            [76, 32],
            [50, 73],
          ]
        : projectsAt;
      const endpoints = compact
        ? [
            [20, 11],
            [17, 49],
            [17, 65],
            [80, 11],
            [83, 49],
            [77, 86],
          ]
        : satellitesAt;
      loc.forEach((point, p) => {
        const origin = place('p' + p, point);
        curve(hub, origin, colors[p], p === 2);
        for (const c of items.filter((t) => t.p === p))
          curve(origin, place('s' + c.i, endpoints[c.i]), colors[p], compact);
      });
    } else {
      label.textContent = 'Select a terminal or note · Esc returns to the ring';
      const root = place('p' + project, [50, 83]);
      group.forEach((c, j) => {
        const x = 50 + (j - (group.length - 1) / 2) * Math.min(100 / group.length, 32);
        const terminal = place('s' + c.i, [x, 30]);
        const issuePos = place('i' + c.i, [x, 55]);
        const file = place('n' + c.i, [x, 10]);
        curve(root, issuePos, colors[c.p], true);
        curve(issuePos, terminal, colors[c.p], true);
        curve(terminal, file, '#dbcafb', true);
      });
    }
    const duration = tree ? 270 : 240;
    const transition = { duration, easing: 'cubic-bezier(.77,0,.175,1)' };
    // Capture the actual onscreen positions so interrupted reversals start in place.
    const from = new Map();
    for (const [id, b] of buttons) {
      if (!b.classList.contains('off')) from.set(id, getComputedStyle(b).transform);
      b.getAnimations().forEach((a) => a.cancel());
    }
    for (const [id, b] of buttons) {
      const to = positions.get(id);
      b.classList.toggle('off', !to);
      b.inert = !to;
      if (!to) continue;
      const transform =
        'translate(' + (to[0] - b.offsetWidth / 2) + 'px,' + (to[1] - b.offsetHeight / 2) + 'px)';
      b.style.transform = transform;
      if (id.startsWith('p'))
        b.setAttribute(
          'aria-label',
          tree ? 'Back to all projects' : 'Open ' + projects[+id.slice(1)] + ' tree',
        );
      if (id.startsWith('p')) b.title = b.getAttribute('aria-label');
      if (animate) {
        const start = from.get(id);
        b.animate(
          [
            {
              transform: start && start !== 'none' ? start : transform + ' scale(.95)',
              opacity: start ? 1 : 0,
            },
            { transform, opacity: 1 },
          ],
          transition,
        );
      }
    }
    // A fast reversal or a change to reduced motion must retire previous layers.
    svg.getAnimations({ subtree: true }).forEach((a) => a.finish());
    const old = svg.firstElementChild;
    while (svg.children.length > 1) svg.lastElementChild.remove();
    const layer = document.createElementNS(ns, 'g');
    layer.innerHTML = art;
    svg.prepend(layer);
    if (animate) {
      layer.animate([{ opacity: 0 }, { opacity: 1 }], transition);
      if (old)
        old
          .animate([{ opacity: 1 }, { opacity: 0 }], {
            duration: 150,
            easing: 'cubic-bezier(.23,1,.32,1)',
          })
          .finished.then(() => old.remove());
    } else if (old) old.remove();
  }
  const observer = new ResizeObserver(() => {
    if (previousSize !== stage.clientWidth + 'x' + stage.clientHeight) layout();
  });
  observer.observe(stage);
  const stopMotion = () => {
    if (reduced.matches) stage.getAnimations({ subtree: true }).forEach((a) => a.finish());
  };
  reduced.addEventListener('change', stopMotion);
  switchMode(false);
  document.fonts.ready.then(() => {
    if (stage.contains(svg)) layout();
  });
  return () => {
    observer.disconnect();
    reduced.removeEventListener('change', stopMotion);
  };
}
