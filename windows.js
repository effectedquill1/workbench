'use strict';

function revealPanel(el) {
  if (
    document.documentElement.classList.contains('keys') ||
    matchMedia('(prefers-reduced-motion: reduce)').matches
  )
    return;
  el.getAnimations()
    .filter((a) => a.id === 'reveal')
    .forEach((a) => a.cancel());
  el.animate(
    [
      { opacity: 0.38, transform: 'translateY(5px) scale(.989)' },
      { opacity: 1, transform: 'translateY(0) scale(1)' },
    ],
    { duration: 210, easing: 'cubic-bezier(.23,1,.32,1)', id: 'reveal' },
  );
}

function dockTerminal() {
  const terminal = $('.terminal');
  if (!terminal.classList.contains('floating')) return;
  release();
  terminal.classList.remove('floating');
  terminal.removeAttribute('style');
  document.body.classList.remove('detached');
  $('#float').setAttribute('aria-pressed', 'false');
  $('#float').title = 'Float terminal';
  $('#float').setAttribute('aria-label', 'Float terminal');
  $('#grip').textContent = 'Herdr';
  refreshSplit();
}
function setupTerminalWindow() {
  const terminal = $('.terminal'),
    bar = $('.terminal .bar');
  const button = $('#float');
  button.onclick = () => {
    if (terminal.classList.contains('floating')) {
      dockTerminal();
      return;
    }
    release();
    const r = terminal.getBoundingClientRect();
    const width = Math.min(r.width, window.innerWidth * 0.7),
      height = Math.min(r.height, window.innerHeight * 0.7);
    Object.assign(terminal.style, {
      left: Math.round(Math.min(r.x + 32, window.innerWidth - width - 14)) + 'px',
      top: Math.round((window.innerHeight - height) / 2) + 'px',
      width: Math.round(width) + 'px',
      height: Math.round(height) + 'px',
    });
    terminal.classList.add('floating');
    document.body.classList.add('detached');
    button.title = 'Dock terminal';
    button.setAttribute('aria-label', 'Dock terminal');
    button.setAttribute('aria-pressed', 'true');
    $('#grip').textContent = 'Herdr · Drag';
    $('#divider').hidden = true;
    revealPanel(terminal);
  };
  let drag;
  bar.onpointerdown = (e) => {
    if (
      e.button !== 0 ||
      !e.isPrimary ||
      !terminal.classList.contains('floating') ||
      e.target.closest('button')
    )
      return;
    release();
    bar.setPointerCapture(e.pointerId);
    drag = { x: e.clientX - terminal.offsetLeft, y: e.clientY - terminal.offsetTop };
  };
  bar.onpointermove = (e) => {
    if (!drag || !bar.hasPointerCapture(e.pointerId)) return;
    terminal.style.left =
      Math.max(0, Math.min(e.clientX - drag.x, innerWidth - terminal.offsetWidth)) + 'px';
    terminal.style.top =
      Math.max(0, Math.min(e.clientY - drag.y, innerHeight - terminal.offsetHeight)) + 'px';
  };
  bar.onlostpointercapture = () => {
    drag = null;
  };
  bar.ondblclick = (e) => {
    if (!e.target.closest('button')) dockTerminal();
  };
  button.onkeydown = (e) => {
    if (!terminal.classList.contains('floating') || !e.key.startsWith('Arrow')) return;
    e.preventDefault();
    const step = e.shiftKey ? 32 : 12;
    const dx = { ArrowLeft: -step, ArrowRight: step }[e.key] || 0;
    const dy = { ArrowUp: -step, ArrowDown: step }[e.key] || 0;
    terminal.style.left =
      Math.max(0, Math.min(terminal.offsetLeft + dx, innerWidth - terminal.offsetWidth)) + 'px';
    terminal.style.top =
      Math.max(0, Math.min(terminal.offsetTop + dy, innerHeight - terminal.offsetHeight)) + 'px';
  };
  window.addEventListener('resize', dockTerminal);
  document.addEventListener('keydown', (event) => {
    if (
      event.key === 'Escape' &&
      !event.shiftKey &&
      !modal.open &&
      !state.typing &&
      !event.target.matches('input,textarea,#transcript') &&
      terminal.classList.contains('floating')
    ) {
      dockTerminal();
      button.focus();
    }
  });
}
function showAppearance(el) {
  el.innerHTML =
    '<p>Choose a backdrop and adjust the panel contrast. Preferences reset when you reload.</p>' +
    '<div class="line"><h3>Wallpaper</h3><div class="wallpapers"></div></div>' +
    '<div class="line"><label for="shade">Panel opacity</label> <output id="opacityValue"></output>' +
    '<input id="shade" type="range" min="50" max="98" step="1"></div>' +
    '<div class="line"><label class="row"><input type="checkbox" id="solidTerm">Solid terminal background</label></div>' +
    '<div class="row end"><button id="defaults">Reset</button><button id="done" class="primary">Done</button></div>';
  const root = document.documentElement;
  const options = { harbor: 'Bosphorus', night: 'Nightfall', plain: 'Solid' };
  const setTheme = (theme) => {
    root.dataset.theme = theme;
    pick('.wallpapers button', (b) => b.setAttribute('aria-pressed', String(b.dataset.theme === theme)));
  };
  for (const [theme, name] of Object.entries(options)) {
    const b = document.createElement('button');
    b.dataset.theme = theme;
    b.textContent = name;
    b.onclick = () => setTheme(theme);
    $('.wallpapers').append(b);
  }
  const solid = $('#solidTerm');
  solid.checked = root.hasAttribute('data-solid-terminal');
  solid.onchange = () => root.toggleAttribute('data-solid-terminal', solid.checked);
  const slider = $('#shade');
  slider.value = Number(root.style.getPropertyValue('--glass') || 0.65) * 100;
  slider.oninput = () => {
    root.style.setProperty('--glass', slider.value / 100);
    $('#opacityValue').textContent = slider.value + '%';
  };
  slider.oninput();
  setTheme(root.dataset.theme || 'harbor');
  $('#defaults').onclick = () => {
    solid.checked = false;
    solid.onchange();
    slider.value = 65;
    slider.oninput();
    setTheme('harbor');
  };
  $('#done').onclick = () => modal.close();
}
