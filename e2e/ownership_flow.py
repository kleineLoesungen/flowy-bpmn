"""End-to-end check of flow ownership and lane roles in the editor.

Usage: python3 -I ownership_flow.py member|outsider
The preview on :4173 runs as "dev" (member of antragsteller) or "bob" (no role).
"""
import os
import sys
import urllib.request

from playwright.sync_api import Page, expect, sync_playwright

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
OUT = HERE


def member_flow(page: Page):
    page.goto(BASE + "/#processes")
    expect(page.locator("#new-process")).to_be_visible()
    expect(page.locator("#no-role-hint")).to_be_hidden()
    expect(page.locator(".app-header .logout")).to_have_attribute("href", "/oauth2/sign_out?rd=%2Fsigned-out")

    # The owner can only be one of the caller's roles.
    page.click("#new-process")
    expect(page.locator("#new-process-owner")).to_have_value("Antragsteller")
    assert picker_options(page, "#new-process-owner") == ["Antragsteller"]
    page.keyboard.press("Escape")
    page.fill("#new-process-name", "Urlaubsantrag")
    page.click("#new-process-form button[type=submit]")
    expect(page.locator("#owner-select")).to_have_value("Antragsteller")
    expect(page.locator(".process-item")).to_have_text("Urlaubsantrag")

    # The first draft has a lane of the owner role with the start event.
    lane = page.locator('#modeler [data-element-id="Lane_1"]')
    expect(lane).to_be_visible()
    lane.click(position={"x": 12, "y": lane.bounding_box()["height"] / 2})
    expect(page.locator("#lane-bar")).to_be_visible()
    expect(page.locator("#lane-role")).to_have_value("Antragsteller")

    # Add a lane below: it has no role yet; a task in it makes the check complain.
    page.locator('.djs-context-pad .entry[data-action="lane-insert-below"]').click()
    lanes = page.locator("#modeler .djs-shape[data-element-id^='Lane_']")
    expect(lanes).to_have_count(2)
    new_lane_id = [i for i in lanes.evaluate_all("els => els.map(e => e.dataset.elementId)") if i != "Lane_1"][0]
    new_lane = page.locator(f'#modeler [data-element-id="{new_lane_id}"]')
    # Measure after starting to create: the lane bar may hide and move the canvas.
    page.locator('.djs-palette .entry[data-action="create.task"]').click()
    page.wait_for_timeout(300)
    box = new_lane.bounding_box()
    page.mouse.move(box["x"] + 300, box["y"] + box["height"] / 2, steps=5)
    page.mouse.click(box["x"] + 320, box["y"] + box["height"] / 2)
    page.keyboard.type("Antrag prüfen")
    canvas = page.locator("#modeler").bounding_box()
    page.mouse.click(canvas["x"] + canvas["width"] - 40, canvas["y"] + canvas["height"] - 40)  # finish typing on empty canvas
    page.click("#check")
    expect(page.locator("#problems")).to_be_visible()
    texts = page.locator("#problem-list li").all_inner_texts()
    print("problems before:", texts)
    assert any("niemand ist zuständig" in text for text in texts), texts
    expect(page.locator(f'[data-element-id="{new_lane_id}"].flowy-problem')).to_have_count(1)

    # Pick the role for the new lane: the lane shows its name, the problem is gone.
    lane_box = new_lane.bounding_box()
    # A lane is selected by its title strip on the left (bpmn-js).
    new_lane.click(position={"x": 12, "y": lane_box["height"] / 2})
    expect(page.locator(f'[data-element-id="{new_lane_id}"].selected')).to_have_count(1)
    expect(page.locator("#lane-bar")).to_be_visible()
    expect(page.locator("#lane-role")).to_have_value("")
    # The list of the picker is really on screen, not cut off by the panel (issue #104).
    page.click("#lane-role")
    listbox = page.locator("#lane-role").get_attribute("aria-controls")
    last = page.locator(f"#{listbox} [role=option]").last
    expect(last).to_be_visible()
    box = last.bounding_box()
    on_top = page.evaluate(
        "([x, y, id]) => document.elementFromPoint(x, y)?.closest('[role=listbox]')?.id === id",
        [box["x"] + box["width"] / 2, box["y"] + box["height"] / 2, listbox],
    )
    assert on_top, "the last option of the lane's role picker is hidden"
    page.keyboard.press("Escape")
    pick(page, "#lane-role", "Vorgesetzte")
    expect(new_lane).to_contain_text("Vorgesetzte")
    page.click("#check")
    expect(page.locator("#problem-list")).not_to_contain_text("niemand ist zuständig")
    expect(page.locator("#problem-list")).to_contain_text("Endereignis")
    print("problems after:", page.locator("#problem-list li").all_inner_texts())
    page.screenshot(path=f"{OUT}/8-lanes.png")

    # Saving stores the role key in the BPMN.
    page.keyboard.press("Control+s")
    expect(page.locator("#status")).to_contain_text("Gespeichert")
    pid = page.evaluate("fetch('/api/store/processes').then(r => r.json()).then(l => l[0].id)")
    draft = urllib.request.urlopen(f"{BASE}/api/store/processes/{pid}/draft").read().decode()
    assert 'partitionElementRef="Role_vorgesetzte"' in draft and 'partitionElementRef="Role_antragsteller"' in draft, draft[:600]

    # Never deployed: deleting removes it for good, after asking.
    page.once("dialog", lambda dialog: dialog.accept())
    page.click("#flow-settings-toggle")
    expect(page.locator("#delete")).to_have_text("Flow löschen")
    page.click("#delete")
    expect(page.locator("#notice")).to_have_text("„Urlaubsantrag“ wurde gelöscht.")
    expect(page.locator(".process-item")).to_have_count(0)

    # A process for the outsider test.
    page.click("#new-process")
    page.fill("#new-process-name", "Reisekosten")
    page.click("#new-process-form button[type=submit]")
    expect(page.locator("#owner-select")).to_have_value("Antragsteller")


def outsider_flow(page: Page):
    page.goto(BASE + "/#processes")
    expect(page.locator("#new-process")).to_be_hidden()
    expect(page.locator("#no-role-hint")).to_be_visible()
    page.click(".process-item")
    expect(page.locator("#owner-label")).to_have_text("Besitzer: Antragsteller")
    expect(page.locator("#flow-settings-toggle")).to_be_hidden()
    expect(page.locator("#delete")).to_be_hidden()
    expect(page.locator("#save")).to_be_hidden()
    expect(page.locator("#notice")).to_have_text("Für diesen Prozess wurde noch keine Version veröffentlicht.")
    page.screenshot(path=f"{OUT}/9-outsider.png")


with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    page = browser.new_page(viewport={"width": 1660, "height": 800})
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    {"member": member_flow, "outsider": outsider_flow}[sys.argv[1]](page)
    browser.close()
    assert not errors, errors
print(f"OWNERSHIP {sys.argv[1]} OK")
