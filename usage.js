(function () {
  'use strict';

  // All six series are fictional. Keep integer tokens and cents so every view
  // reconciles to the same totals. No provider account or network is involved.
  const agents = ['Claude Code', 'Codex'];
  const projects = ['Campus Portal', 'Inventory', 'Service Desk'];
  const volume = [
    32, 62, 9, 2, 15, 51, 34, 8, 8, 21, 7, 33, 36, 17, 91, 43, 12, 21, 38, 10, 8, 18, 36, 60, 19, 5, 22,
    41, 86, 35,
  ];
  const sample = volume.flatMap((weight, i) =>
    agents.flatMap((agent, a) =>
      projects.map((project, p) => {
        const tokens = weight * (4 - p) * (80 + ((i * 79 + a * 41 + p * 127) % 220));
        const cents = Math.round(tokens * (a ? 0.00041 : 0.00059));
        return { day: i + 1, agent, project, tokens, cents };
      }),
    ),
  );
  const sum = (rows, key) => rows.reduce((total, row) => total + row[key], 0);
  const money = (cents) => '$' + (cents / 100).toFixed(2);
  const count = (tokens) => tokens.toLocaleString('en-US');

  function breakdown(rows, key, labels, metric) {
    const total = sum(rows, metric);
    const groups = labels
      .map((name) => {
        const subset = rows.filter((row) => row[key] === name);
        return { name, tokens: sum(subset, 'tokens'), cents: sum(subset, 'cents') };
      })
      .sort((a, b) => b[metric] - a[metric]);
    return `<table>
      <caption>By ${key}</caption>
      <thead><tr><th scope="col">${key === 'agent' ? 'Agent' : 'Project'}</th>
      <th scope="col">Tokens</th><th scope="col">Cost</th></tr></thead>
      <tbody>${groups
        .map(
          (row) => `<tr>
        <th scope="row">${row.name}
          <span class="usage-share" aria-hidden="true"><span style="width:${(100 * row[metric]) / total}%"></span></span>
        </th><td>${count(row.tokens)}</td><td>${money(row.cents)}</td>
      </tr>`,
        )
        .join('')}</tbody>
    </table>`;
  }

  function plot(target, daily, metric) {
    const isCost = metric === 'cents';
    const values = daily.map((point) => point[metric]);
    const unit = isCost ? 25 : 50000;
    const ceiling = Math.ceil(Math.max(...values) / (3 * unit)) * 3 * unit;
    const last = daily.length - 1;
    const x = (i) => (100 * i) / last;
    const y = (i) => 100 * (1 - values[i] / ceiling);
    const path = daily.map((_, i) => (i ? 'L' : 'M') + x(i) + ' ' + y(i)).join(' ');
    const tick = (n) => (isCost ? money(n) : n ? n / 1000 + 'k' : '0');

    target.innerHTML = `
      <div class="usage-y" aria-hidden="true">
        ${[3, 2, 1, 0].map((i) => '<span>' + tick((i * ceiling) / 3) + '</span>').join('')}
      </div>
      <div class="usage-plot">
        <svg aria-hidden="true" viewBox="0 0 100 100" preserveAspectRatio="none">
          <defs><linearGradient id="usageFill" x1="0" y1="0" x2="0" y2="1">
            <stop stop-color="currentColor" stop-opacity=".28"/>
            <stop offset="1" stop-color="currentColor" stop-opacity="0"/>
          </linearGradient></defs>
          <path d="M0 0H100 M0 33.333H100 M0 66.667H100 M0 100H100"
            fill="none" stroke="#ffffff24" vector-effect="non-scaling-stroke"/>
          <path d="${path} L100 100 H0 Z" fill="url(#usageFill)"/>
          <path d="${path}" fill="none" stroke="currentColor" stroke-width="2"
            stroke-linecap="round" stroke-linejoin="round" vector-effect="non-scaling-stroke"/>
        </svg>
        <div class="usage-cursor" aria-hidden="true" hidden><span></span></div>
        <div class="usage-hint" aria-hidden="true" hidden></div>
        <input type="range" min="0" max="${last}" value="${last}" step="1"
          aria-label="Daily ${isCost ? 'cost' : 'tokens'}. Use arrow keys to inspect each day.">
      </div>
      <div class="usage-x" aria-hidden="true">${[0, 1, 2, 3]
        .map((i) => '<span>Nov ' + daily[Math.round((last * i) / 3)].day + '</span>')
        .join('')}</div>`;

    const slider = target.querySelector('input');
    const cursor = target.querySelector('.usage-cursor');
    const hint = target.querySelector('.usage-hint');
    function select(i, visible = true) {
      const day = daily[i];
      const label = `Nov ${day.day} · ${money(day.cents)} · ${count(day.tokens)} tokens`;
      slider.value = i;
      slider.setAttribute('aria-valuetext', label);
      cursor.hidden = hint.hidden = !visible;
      cursor.style.left = x(i) + '%';
      cursor.firstChild.style.top = y(i) + '%';
      hint.style.left = 'clamp(72px, ' + x(i) + '%, 100% - 72px)';
      hint.style.top = y(i) > 50 ? '2px' : 'auto';
      hint.style.bottom = y(i) > 50 ? 'auto' : '2px';
      hint.innerHTML = `<b>Nov ${day.day} · ${money(day.cents)}</b>${count(day.tokens)} tokens`;
    }
    select(last, false);
    slider.onpointermove = (event) => {
      if (event.pointerType !== 'mouse') return;
      const box = slider.getBoundingClientRect();
      const fraction = Math.min(1, Math.max(0, (event.clientX - box.left) / box.width));
      select(Math.round(fraction * last));
    };
    slider.oninput = slider.onfocus = slider.onclick = () => select(+slider.value);
    slider.onblur = () => {
      cursor.hidden = hint.hidden = true;
    };
    slider.onpointerleave = () => {
      if (!slider.matches(':focus-visible')) cursor.hidden = hint.hidden = true;
    };
  }

  window.showUsage = function (container) {
    let days = 30;
    let metric = 'cents';
    container.scrollTop = 0;
    container.innerHTML = `
      <div class="usage-tools">
        <span class="usage-dates"></span>
        <div class="usage-pick" role="group" aria-label="Daily metric">
          <button data-metric="cents">Cost</button><button data-metric="tokens">Tokens</button>
        </div>
        <div class="usage-pick" role="group" aria-label="Time range">
          <button data-days="7" aria-label="Last 7 days">7d</button>
          <button data-days="30" aria-label="Last 30 days">30d</button>
        </div>
      </div>
      <div class="usage-trend">
        <div class="usage-summary" aria-live="polite"></div>
        <div class="usage-chart"></div>
      </div>
      <div class="usage-groups"></div>
      <div class="usage-disclaimer">Fictional usage and costs for this preview. No account is connected.</div>`;

    const find = (selector) => container.querySelector(selector);
    const buttons = [...container.querySelectorAll('.usage-pick button')];
    function render() {
      const start = 31 - days;
      const rows = sample.filter((row) => row.day >= start);
      const daily = Array.from({ length: days }, (_, i) => {
        const day = start + i;
        const subset = rows.filter((row) => row.day === day);
        return { day, tokens: sum(subset, 'tokens'), cents: sum(subset, 'cents') };
      });
      const cost = sum(rows, 'cents');
      const tokens = sum(rows, 'tokens');
      const isCost = metric === 'cents';
      for (const button of buttons) {
        button.setAttribute(
          'aria-pressed',
          button.dataset.metric === metric || +button.dataset.days === days,
        );
      }
      find('.usage-dates').textContent = 'Sample data · Nov ' + start + '–30';
      const trend = find('.usage-trend');
      trend.dataset.metric = metric;
      find('.usage-summary').innerHTML = `
        <div>Estimated ${isCost ? 'cost' : 'tokens'}</div>
        <strong>${isCost ? money(cost) : count(tokens)}</strong>
        <div>${isCost ? count(tokens) + ' tokens' : money(cost) + ' total cost'}</div>
        <div class="usage-average">${isCost ? money(cost / days) : count(Math.round(tokens / days)) + ' tokens'} per day</div>`;
      plot(find('.usage-chart'), daily, metric);
      find('.usage-groups').innerHTML =
        breakdown(rows, 'agent', agents, metric) + breakdown(rows, 'project', projects, metric);
    }
    for (const button of buttons) {
      button.onclick = () => {
        if (button.dataset.days) days = +button.dataset.days;
        else metric = button.dataset.metric;
        render();
      };
    }
    render();
  };
})();
