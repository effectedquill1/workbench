'use strict';

// Redmine fields describe the issue. Switching its terminal leaves them intact.
(() => {
  const fields = {
    1842: { status: 'In progress', mine: true },
    1857: { status: 'In review', overdue: true },
    1861: { status: 'New' },
    2104: { status: 'In progress', mine: true, overdue: true },
    2110: { status: 'New', mine: true },
    902: { status: 'Closed' },
  };
  const options = {
    all: ['All issues', () => true],
    mine: ['Assigned to me', (item) => item.mine],
    open: ['Open', (item) => item.status !== 'Closed'],
    closed: ['Closed', (item) => item.status === 'Closed'],
    overdue: ['Overdue', (item) => item.status !== 'Closed' && item.overdue],
  };

  // Browsing a subset of a project must never change the import scope.
  function filter(id, label, controls) {
    let value = 'all';

    function refresh(container) {
      const active = value !== 'all';
      container.querySelector('select').value = value;
      container.querySelector('button').hidden = !active;
      container.classList.toggle('is-filtered', active);
    }

    function mount(container, onChange) {
      container.classList.add('issue-filter');
      container.innerHTML = `
        <div class="issue-filter-field">
          <svg aria-hidden="true" viewBox="0 0 16 16" width="16" height="16">
            <path d="M1.5 3.5h13M4 8h8m-5.5 4.5h3"/>
          </svg>
          <select></select>
          <svg aria-hidden="true" viewBox="0 0 16 16" width="14" height="14">
            <path d="m4 6 4 4 4-4"/>
          </svg>
        </div>
        <button type="button">
          <svg aria-hidden="true" viewBox="0 0 16 16" width="16" height="16">
            <path d="m4 4 8 8m-8 0 8-8"/>
          </svg>
        </button>`;
      const select = container.querySelector('select');
      const reset = container.querySelector('button');
      select.id = id;
      select.setAttribute('aria-label', label);
      select.setAttribute('aria-controls', controls);
      reset.title = 'Clear ' + label.toLowerCase();
      reset.setAttribute('aria-label', reset.title);
      for (const [key, [text]] of Object.entries(options)) {
        select.add(new Option(text, key));
      }
      select.onchange = () => {
        value = select.value;
        refresh(container);
        onChange();
      };
      reset.onclick = () => {
        select.focus();
        clear();
        onChange();
      };
      refresh(container);
    }

    function clear() {
      value = 'all';
      const select = document.getElementById(id);
      if (select) refresh(select.closest('.issue-filter'));
    }

    function matches(issue) {
      const item = fields[issue.id];
      return value === 'all' || Boolean(item && options[value][1](item));
    }
    return { mount, clear, matches };
  }

  const rail = filter('issueFilter', 'Issue filter', 'railBody');
  const sync = filter('syncFilter', 'Sync filter', 'dryRun');
  window.issueFilterBar = rail.mount;
  window.issueMatches = rail.matches;
  window.clearIssueFilter = rail.clear;
  window.issueSyncFilter = sync.mount;
  window.syncMatches = sync.matches;
  window.redmineStatus = (issue) => fields[issue.id]?.status ?? 'Unknown';
  window.redmineDetails = (issue) => {
    const item = fields[issue.id];
    return [window.redmineStatus(issue), item?.mine && 'Assigned to me', item?.overdue && 'Overdue']
      .filter(Boolean)
      .join(' · ');
  };
})();
