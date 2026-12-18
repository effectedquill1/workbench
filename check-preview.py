"""Run the local interaction tests with Python Playwright. Pass firefox as an optional argument."""
from pathlib import Path
import sys
from playwright.sync_api import sync_playwright

base = Path(__file__).resolve().parent
with sync_playwright() as pw:
    engine = pw.firefox if sys.argv[1:] == ["firefox"] else pw.chromium
    browser = engine.launch(headless=True)
    page = browser.new_page(viewport={'width': 1440, 'height': 900})
    page.set_default_timeout(8000)
    errors, network = [], []
    page.on('pageerror', lambda e: errors.append(str(e)))
    page.on('console', lambda m: errors.append(m.text) if m.type == 'error' else None)
    page.on('request', lambda r: network.append(r.url) if r.url.startswith('http') else None)
    page.clock.install()
    page.goto((base/'Workbench.html').as_uri())
    click, field = page.click, page.locator
    assert not errors, errors
    assert 'redirect' in page.inner_text('h1')
    page.select_option('#issueFilter','overdue')
    assert field('.ticket').count()==1
    assert '1857' in page.inner_text('.ticket')
    page.select_option('#issueFilter','closed')
    assert field('#clearQuery').is_visible()
    click('[data-p="2"]')
    assert '902' in page.inner_text('#status')
    page.select_option('#issueFilter','all')
    click('[data-p="0"]')
    click('#float')
    assert field('.terminal.floating').count()
    x_before = field('.terminal').bounding_box()['x']
    page.press('#float','ArrowRight')
    assert field('.terminal').bounding_box()['x']>x_before
    page.keyboard.press('Escape')
    assert not field('.terminal.floating').count()
    click('#settingsBtn')
    click('[data-theme="night"]')
    assert field('html').get_attribute('data-theme')=='night'
    click('#solidTerm')
    assert page.evaluate("document.documentElement.hasAttribute('data-solid-terminal')")
    click('#defaults')
    assert not page.evaluate("document.documentElement.hasAttribute('data-solid-terminal')")
    click('#done')
    click('#usageBtn')
    click('[data-days="7"]')
    click('[data-metric="tokens"]')
    assert field('.usage-summary strong').first.is_visible()
    click('#close')
    page.keyboard.press('/')
    assert page.evaluate('document.activeElement.id') == 'query'
    page.fill('#query','absent-project')
    assert field('#clearQuery').is_visible()
    page.press('#query','Escape')
    assert page.input_value('#query')==''
    page.fill('#query','2104')
    page.press('#query','Enter')
    assert 'stock' in page.inner_text('h1')
    assert page.evaluate('document.activeElement.dataset.case') == '3'
    page.keyboard.press('/')
    page.fill('#query','inventory')
    page.press('#query','ArrowDown')
    assert page.evaluate('document.activeElement.dataset.case') == '3'
    page.keyboard.press('ArrowDown')
    assert page.evaluate('document.activeElement.dataset.case') == '4'
    assert field('.ticket').count()==2
    click('[data-case="3"]')
    assert 'stock' in page.inner_text('h1')
    click('[data-p="0"]')
    page.press('#sessions button >> nth=0','ArrowRight')
    assert page.evaluate('document.activeElement.textContent').strip()=='Codex'
    page.keyboard.press('End')
    assert page.evaluate('document.activeElement.textContent').strip()=='Fish'
    def split():
        return int(field('#divider').get_attribute('aria-valuenow'))
    assert split()==63
    page.press('#divider','ArrowLeft')
    assert split()==61
    box=field('#divider').bounding_box()
    x,y=box['x']+6,box['y']+20
    page.mouse.move(x,y)
    page.mouse.down()
    page.mouse.move(x+80,y,steps=3)
    page.mouse.up()
    assert split()>63
    page.press('#divider','Enter')
    assert split()==63
    click('#noteBody input >> nth=1')
    click('#edit')
    page.fill('#editor','Draft ğ ş ı İ <b>trying</b>')
    click('#edit')
    click('#noteTypes button >> nth=1')
    assert field('#edit').is_hidden()
    click('#noteTypes button >> nth=0')
    click('#expand')
    assert field('#notes').is_hidden()
    click('#noteToggle')
    assert 'Draft ğ ş ı İ <b>' in page.inner_text('#noteBody')
    assert not field('#noteBody b').count()
    with page.expect_download() as exported:
        click('#exportNote')
    assert exported.value.suggested_filename=='note-1842.md'
    markdown=exported.value.path().read_text()
    assert 'Draft ğ ş ı İ <b>trying</b>' in markdown and markdown.count('- [x]')==2
    assert split()==68
    click('#hideNotes')
    click('#nav button >> nth=2')
    assert field('.orbitSession:not(.off)').count()==6
    click('[data-orb="p0"]')
    assert field('#orbit.tree').count()==1
    assert field('.orbitNote:not(.off)').count()==3
    page.keyboard.press('Escape')
    assert field('#orbit.tree').count()==0
    page.emulate_media(reduced_motion='reduce')
    click('[data-orb="p1"]')
    assert field('.orbitIssue:not(.off)').count()==2
    assert page.evaluate("document.querySelector('#orbit').getAnimations({subtree:true}).every(a=>a.playState!='running')")
    click('[data-orb="n3"]')
    assert field('#notes').is_visible() and '2104' in page.inner_text('#status')
    page.emulate_media(reduced_motion='no-preference')
    click('#nav button >> nth=2')
    click('#listMode')
    assert field('.node').count()==6
    assert 'Needs you' in page.inner_text('.node[data-link="1"]')
    assert 'Fish' in page.inner_text('.node[data-link="0"]')
    assert 'Idle' == field('.node[data-link="0"]').get_attribute('data-status')
    click('#agentList button >> nth=0')
    assert field('body.focus').count() and field('#notes').is_hidden()
    click('#expand')
    assert '1857' in page.inner_text('#status') and 'Codex' in page.inner_text('#status')
    click('[data-case="0"]')
    assert 'Fish' in page.inner_text('#status')
    assert field('#noteBody input').nth(1).is_checked()
    click('#take')
    page.fill('#echo','hello ğ ş ı İ')
    page.press('#echo','Enter')
    assert 'hello ğ ş ı İ' in page.inner_text('#transcript')
    page.press('#echo','Shift+Escape')
    assert field('#take').is_visible()
    click('#take')
    page.keyboard.press('Tab')
    assert page.evaluate('document.activeElement.id')=='release'
    page.keyboard.press('Enter')
    assert field('#take').is_visible()
    click('#take')
    click('#release')
    assert field('#take').is_visible()
    click('#take')
    click('#edit')
    assert field('#take').is_visible()
    click('#edit')
    click('#take')
    click('#sessions button >> nth=0')
    assert field('#take').is_visible()
    click('#take')
    page.fill('#echo','discard on blur')
    click('#nav button >> nth=1')
    assert field('#take').is_visible()
    click('#take')
    assert not page.input_value('#echo')
    page.clock.fast_forward(60100)
    assert field('#take').is_visible()
    click('#nav button >> nth=2')
    click('#listMode')
    selected=field('.node[aria-pressed=true]')
    assert selected.locator('.openFocus span').bounding_box()['width']>50
    selected.press('Enter')
    assert field('body.focus').count() and field('#take').is_visible()
    click('#nav button >> nth=2')
    click('#listMode')
    click('#network button >> nth=0')
    assert field('body.focus').count()
    assert page.evaluate('document.activeElement.id')=='expand'
    page.press('#nav button >> nth=1','ArrowLeft')
    assert field('body.desk').count()
    assert page.evaluate('document.activeElement.textContent').strip()=='Desk'
    click('#syncBtn')
    assert '8 generated' in page.inner_text('#dryRun')
    click('.import >> nth=2')
    assert '10 generated' in page.inner_text('#dryRun')
    page.select_option('#syncFilter','overdue')
    assert '6 generated' in page.inner_text('#dryRun')
    assert '1842' not in page.inner_text('#dryRun')
    page.select_option('#syncFilter','all')
    assert '10 generated' in page.inner_text('#dryRun')
    click('#offline')
    assert 'unavailable' in page.inner_text('#dryRun')
    click('#syncDone')
    click('#reviewBtn')
    assert field('.phase').count()==6
    click('#modalNav button >> nth=1')
    assert 'Amber' in page.inner_text('#modalBody')
    click('#modalNav button >> nth=2')
    click('input[value="Focus"]')
    page.fill('#feedback','Keep the notes visible.')
    click('#close')
    click('#reviewBtn')
    click('#modalNav button >> nth=2')
    with page.expect_download() as event:
        click('#save')
    data=event.value.path().read_text()
    assert 'Open Focus' in data and 'Keep the notes visible' in data
    click('#close')
    for width,height in [(1920,1080),(1366,768),(1024,720),(941,720),(390,844),(360,740)]:
        page.set_viewport_size(dict(width=width,height=height))
        for idx in range(3):
            field('#nav button').nth(idx).click()
            assert page.evaluate('document.documentElement.scrollWidth')<=width
            if idx == 0 and width > 940:
                assert field('#divider').is_visible()
                assert int(field('#divider').get_attribute('aria-valuemin'))<=split()<=int(field('#divider').get_attribute('aria-valuemax'))
                assert int(field('#divider').get_attribute('aria-valuemin'))<int(field('#divider').get_attribute('aria-valuemax'))
            if idx == 2:
                click('[data-orb="p0"]')
                assert field('.orbitNote:not(.off)').count()==3
                click('#overview')
                click('#listMode')
                assert 'Needs you' in page.inner_text('.node[data-link="1"]')
    assert not errors and not network, (errors,network)
    browser.close()
    print('PASS · filters, appearance, floating terminal, usage, orbit, reduced motion, keyboard search and tabs, divider drag, note export, focus, map, terminal release, timeout, sync, review download, viewport checks, no network requests')
