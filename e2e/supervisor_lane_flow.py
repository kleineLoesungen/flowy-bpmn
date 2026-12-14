"""A lane for the supervisor of the instance creator: pick it, save, check, deploy."""
import os
import json
import sys
import time
import urllib.request

from playwright.sync_api import expect, sync_playwright

# Paths relative to this folder; CHROME picks a browser, otherwise Playwright's own.
HERE = os.path.dirname(os.path.abspath(__file__))
# Playwright's headless shell always denies notifications, so without $CHROME the full Chromium runs.
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}

def pick(page, selector, label):
    """Chooses `label` in a search picker: type it, then click the exact entry."""
    page.click(selector)
    page.fill(selector, label)
    listbox = page.locator(selector).get_attribute("aria-controls")
    page.locator(f"#{listbox} [role=option]").filter(has=page.get_by_text(label, exact=True)).first.click()


def picker_options(page, selector):
    """Labels a search picker offers for an empty query."""
    page.click(selector)
    listbox = page.locator(selector).get_attribute("aria-controls")
    return page.locator(f"#{listbox} [role=option] > span:first-child").all_inner_texts()


def go(page, view):
    """Opens a view from the bottom bar, or from "Mehr"."""
    if view in ("elements", "deputies", "roles"):
        page.click('#app-nav button[data-view="more"]')
        page.click(f'.menu-item[data-view="{view}"]')
    else:
        page.click(f'#app-nav button[data-view="{view}"]')


BASE = "http://localhost:4173"
NAME = f"Freigabe {int(time.time())}"
FIXTURE = open(sys.argv[1]).read().replace('flowy:role="staff"', 'flowy:role="antragsteller"')
SUPERVISOR = 'flowy:performer="creator-supervisor"'


def api(method, path, body=None, ctype="application/xml"):
    request = urllib.request.Request(f"{BASE}/api/store{path}", method=method, data=body and body.encode())
    if body:
        request.add_header("Content-Type", ctype)
    with urllib.request.urlopen(request) as response:
        text = response.read().decode()
        return json.loads(text) if "json" in response.headers.get("Content-Type", "") else text


with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    page = browser.new_page(viewport={"width": 1300, "height": 800})
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE + "/#processes")
    page.click("#new-process")
    page.fill("#new-process-name", NAME)
    page.click("#new-process-form button[type=submit]")
    expect(page.locator('#modeler [data-element-id="Lane_1"]')).to_be_visible()
    pid = page.evaluate(f"fetch('/api/store/processes').then(r => r.json()).then(l => l.find(p => p.name === {NAME!r}).id)")

    # The approval fixture with the review lane given to the supervisor.
    xml = FIXTURE.replace('flowy:role="team-leads"', SUPERVISOR)
    api("PUT", f"/processes/{pid}/draft", xml)
    page.reload()
    page.locator(".process-item", has_text=NAME).click()
    lead = page.locator('#modeler [data-element-id="Lane_Lead"]')
    expect(lead).to_be_visible()
    lead.click(position={"x": 15, "y": lead.bounding_box()["height"] / 2})  # title strip
    expect(page.locator("#lane-bar")).to_be_visible()
    expect(page.locator("#lane-role")).to_have_value("Vorgesetzter des Instanzerstellers")
    page.click("#lane-role")
    groups = page.locator(".picker-group").all_inner_texts()
    assert [g.lower() for g in groups] == ["person", "rollen (jedes mitglied)"], groups
    page.keyboard.press("Escape")

    # Switch to a role and back: only one of both is stored.
    pick(page, "#lane-role", "Vorgesetzte")
    expect(lead).to_contain_text("Vorgesetzte")
    pick(page, "#lane-role", "Vorgesetzter des Instanzerstellers")
    expect(lead).to_contain_text("Vorgesetzter des Erstellers")
    page.keyboard.press("Control+s")
    expect(page.locator("#status")).to_contain_text("Gespeichert")
    draft = api("GET", f"/processes/{pid}/draft")
    lane = draft[draft.index('id="Lane_Lead"') - 30: draft.index('id="Lane_Lead"') + 200]
    # Saved in the standard form (issue #97): the lane names the performer's resource.
    assert 'partitionElementRef="Performer_creator-supervisor"' in lane and "Role_" not in lane, lane
    assert '<bpmn:resource id="Performer_creator-supervisor"' in draft and "flowy:performer" not in draft, draft

    # Check and deploy work without a role for that lane.
    page.click("#check")
    expect(page.locator("#notice")).to_have_attribute("data-kind", "success")
    page.click("#deploy")
    expect(page.locator("#notice")).to_have_text("Version 1 ist veröffentlicht.")
    page.screenshot(path=f"{HERE}/14-supervisor-lane.png")

    # The start lane must keep a role.
    api("PUT", f"/processes/{pid}/draft", FIXTURE.replace('flowy:role="antragsteller"', SUPERVISOR))
    page.reload()
    page.locator(".process-item", has_text=NAME).click()
    page.click("#check")
    expect(page.locator("#problem-list")).to_contain_text("Das Startereignis braucht eine Lane mit Rolle")
    browser.close()
    assert not errors, errors
print("SUPERVISOR LANE OK")
