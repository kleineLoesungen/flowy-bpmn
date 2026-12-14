"""End-to-end check of the editor against a running Store.

Usage: python3 -I editor_flow.py <approval.bpmn> admin|user
The preview server on :4173 must run with the matching identity (vite proxy).
"""
import os
import json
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


def go(page, view):
    """Opens a view from the bottom bar, or from "Mehr"."""
    if view in ("elements", "deputies", "roles"):
        page.click('#app-nav button[data-view="more"]')
        page.click(f'.menu-item[data-view="{view}"]')
    else:
        page.click(f'#app-nav button[data-view="{view}"]')


BASE = "http://localhost:4173"
APPROVAL = open(sys.argv[1]).read().replace('flowy:role="staff"', 'flowy:role="antragsteller"').replace('flowy:role="team-leads"', 'flowy:role="vorgesetzte"')
PHASE = sys.argv[2]
OUT = HERE


def api(method, path, body=None, ctype="application/xml"):
    request = urllib.request.Request(
        f"{BASE}/api/store{path}", method=method,
        data=body.encode() if body else None, headers={"Content-Type": ctype})
    with urllib.request.urlopen(request) as response:
        return response.status, response.read().decode()


def covered_by(page: Page, below: str, bar: str) -> bool:
    """Whether the bar, not the element below it, is what shows where they overlap."""
    # Wait for the bar's slide-in to end before looking.
    page.wait_for_timeout(300)
    # Looks at the middle of where both overlap; overlapping nowhere fails.
    return page.evaluate(
        """([below, bar]) => {
            const a = document.querySelector(below).getBoundingClientRect();
            const b = document.querySelector(bar).getBoundingClientRect();
            const left = Math.max(a.left, b.left), right = Math.min(a.right, b.right);
            const top = Math.max(a.top, b.top), bottom = Math.min(a.bottom, b.bottom);
            if (left >= right || top >= bottom) return false;
            const shown = document.elementFromPoint((left + right) / 2, (top + bottom) / 2);
            return document.querySelector(bar).contains(shown);
        }""",
        [below, bar],
    )


def empty_canvas(page):
    """A point on the canvas away from the diagram, as for a click on the background."""
    # Switching to the draft shows the modeler a moment later.
    expect(page.locator("#modeler")).to_be_visible()
    box = page.locator("#modeler").bounding_box()
    return box["x"] + box["width"] - 60, box["y"] + box["height"] - 120


def admin_flow(page: Page):
    # 1. Create a process; it opens with an empty diagram.
    page.goto(BASE + "/#processes")
    expect(page.locator("#user")).to_have_text("dev")
    page.click("#new-process")
    page.fill("#new-process-name", "Urlaubsantrag")
    page.click("#new-process-form button[type=submit]")
    expect(page.locator("#process-name")).to_have_text("Urlaubsantrag")
    expect(page.locator("#modeler .djs-element").first).to_be_visible()

    # 2. Checking the empty process lists a process-level problem in German.
    page.click("#check")
    expect(page.locator("#problems")).to_be_visible()
    print("empty check:", page.locator("#problem-list li").all_inner_texts())
    assert page.locator(".flowy-problem").count() == 0

    # 3. Deploying saves first and is rejected with problems.
    page.click("#deploy")
    expect(page.locator("#notice")).to_have_attribute("data-kind", "error")

    # 4. An invalid element is listed, marked and selectable.
    pid = json.loads(api("GET", "/processes", ctype="application/json")[1])[0]["id"]
    invalid = APPROVAL.replace('<bpmn:userTask id="Payroll" name="Inform payroll" />',
                               '<bpmn:serviceTask id="Payroll" name="Inform payroll" />')
    api("PUT", f"/processes/{pid}/draft", invalid)
    page.reload()
    page.click(".process-item")
    page.click("#deploy")
    expect(page.locator('[data-element-id="Payroll"].flowy-problem')).to_have_count(1)
    page.locator(".problem-link").first.click()
    expect(page.locator('[data-element-id="Payroll"].selected')).to_have_count(1)
    page.screenshot(path=f"{OUT}/3-invalid-draft.png")

    # 5. A valid draft passes the check and deploys; deploying again is refused.
    api("PUT", f"/processes/{pid}/draft", APPROVAL)
    page.reload()
    page.click(".process-item")
    page.click("#check")
    expect(page.locator("#notice")).to_have_attribute("data-kind", "success")
    page.click("#deploy")
    expect(page.locator("#notice")).to_have_text("Version 1 ist veröffentlicht.")
    # Without changes the flow shows that version; nothing to publish again.
    expect(page.locator("#view-latest")).to_be_checked()
    expect(page.locator("#view-latest-option")).to_have_text("Version 1")
    # Nothing older yet, so no history (issue #104).
    expect(page.locator("#version-history")).to_be_hidden()
    expect(page.locator("#deploy")).to_be_hidden()
    expect(page.locator("#read-only-hint")).to_contain_text("sobald du etwas änderst")
    page.reload()
    page.click(".process-item")
    expect(page.locator("#view-latest")).to_be_checked()
    expect(page.locator("#save")).to_be_hidden()

    # 6. Editing in the modeler: new task with label, unsaved warning, Ctrl+S.
    dialogs = []
    page.on("dialog", lambda dialog: (dialogs.append(dialog.message), dialog.dismiss()))
    canvas = page.locator("#modeler").bounding_box()
    page.locator('.djs-palette .entry[data-action="create.task"]').click()
    page.mouse.move(canvas["x"] + 300, canvas["y"] + 120, steps=5)
    page.mouse.click(canvas["x"] + 320, canvas["y"] + 115)
    page.keyboard.type("Neue Aufgabe")
    expect(page.locator("#status")).to_have_text("Ungespeicherte Änderungen")
    # The first change turns it into the draft.
    expect(page.locator("#view-draft")).to_be_checked()
    expect(page.locator("#deploy")).to_be_visible()
    # Draft actions are icons, named for screen readers and in tooltips (issue #104).
    for button, name in [("#save", "Speichern"), ("#deploy", "Veröffentlichen"), ("#check", "Prüfen"), ("#arrange", "Anordnen")]:
        expect(page.locator(button)).to_have_attribute("aria-label", name)
        expect(page.locator(button)).to_have_attribute("title", name)
    expect(page.get_by_role("button", name="Speichern")).to_be_visible()
    page.click("#view-latest-option")
    assert dialogs
    expect(page.locator("#view-draft")).to_be_checked()
    page.keyboard.press("Control+s")
    expect(page.locator("#status")).to_contain_text("Gespeichert")
    assert "Neue Aufgabe" in api("GET", f"/processes/{pid}/draft")[1]
    page.click("#check")
    expect(page.locator("#problems")).to_be_visible()
    print("unconnected task:", page.locator("#problem-list li").all_inner_texts())
    page.screenshot(path=f"{OUT}/4-edited.png")

    # 7. Version 1 read-only.
    page.click("#view-latest-option")
    expect(page.locator("#viewer")).to_be_visible()
    expect(page.locator("#save")).to_be_hidden()

    # 8. Older versions wait in the history; the switch keeps draft and latest.
    api("PUT", f"/processes/{pid}/draft", APPROVAL.replace('name="Inform payroll"', 'name="Lohnbüro informieren"'))
    page.reload()
    page.click(".process-item")
    expect(page.locator("#view-draft")).to_be_checked()
    page.click("#deploy")
    expect(page.locator("#notice")).to_have_text("Version 2 ist veröffentlicht.")
    expect(page.locator("#view-latest-option")).to_have_text("Version 2")
    history = page.locator("#version-history")
    expect(history).to_be_visible()
    page.select_option("#version-history", "1")
    expect(page.locator("#viewer")).to_be_visible()
    expect(page.locator("#view-latest")).not_to_be_checked()
    expect(page.locator("#view-draft")).not_to_be_checked()
    page.screenshot(path=f"{OUT}/4b-history.png")

    # 9. With nothing selected, the column holds the settings (issue #111).
    page.click("#view-draft-option")
    page.mouse.click(*empty_canvas(page))
    expect(page.locator("#selection-bar #flow-settings")).to_be_visible()
    page.locator('#modeler [data-element-id="Review"]').click()
    expect(page.locator("#flow-settings")).to_be_hidden()
    page.click("#flow-settings-toggle")
    expect(page.locator("#flow-settings")).to_be_visible()
    expect(page.locator("#rename-input")).to_be_focused()

    # 10. Bars float over the diagram once loosened, and the browser remembers it.
    #     Floating out of sight, they are hidden, not only moved away.
    canvas_width = page.locator("#modeler").bounding_box()["width"]
    page.click("#flows-pin")
    page.click("#panel-pin")
    expect(page.locator("#flows-pin")).to_have_attribute("aria-pressed", "false")
    expect(page.locator("#panel-pin")).to_have_attribute("aria-label", "Leiste anheften")
    page.mouse.move(*empty_canvas(page))
    expect(page.locator("#flows-sidebar")).to_be_hidden()
    assert page.locator("#modeler").bounding_box()["width"] > canvas_width + 300
    page.reload()
    # Without an open flow the list is all there is, so it shows.
    expect(page.locator("#flows-sidebar")).to_be_visible()
    page.locator(".process-item", has_text="Urlaubsantrag").click()
    expect(page.locator("#flows-sidebar")).to_be_hidden()
    page.click("#flows-open")
    expect(page.locator("#flows-sidebar")).to_be_visible()
    # The diagram's own overlays stay beneath a floating bar.
    assert covered_by(page, "#modeler .djs-palette", "#flows-sidebar")
    page.locator(".process-item", has_text="Urlaubsantrag").click()
    expect(page.locator("#flows-sidebar")).to_be_hidden()
    # Selecting something brings the floating column.
    expect(page.locator("#selection-bar")).to_be_hidden()
    # A task near the right edge ends up beneath the column it brings, and so
    # does its context pad.
    page.locator('#modeler [data-element-id="Payroll"]').click()
    expect(page.locator("#selection-bar")).to_be_visible()
    assert covered_by(page, "#modeler .bjs-powered-by", "#selection-bar")
    assert covered_by(page, "#modeler .djs-context-pad.open", "#selection-bar")
    page.screenshot(path=f"{OUT}/4c-floating.png")
    page.click("#panel-pin")
    page.click("#flows-open")
    page.click("#flows-pin")
    expect(page.locator("#flows-open")).to_be_hidden()

    # 11. Renaming the flow names its pool in the diagram too (issue #110),
    #    without leaving unsaved changes behind.
    page.click("#view-draft-option")
    expect(page.locator("#status")).not_to_contain_text("Ungespeichert")
    page.click("#flow-settings-toggle")
    page.fill("#rename-input", "Urlaub neu")
    page.press("#rename-input", "Enter")
    expect(page.locator("#process-name")).to_have_text("Urlaub neu")
    expect(page.locator('#modeler [data-element-id="Participant_1"] text')).to_contain_text("Urlaub neu")
    expect(page.locator("#status")).not_to_contain_text("Ungespeichert")
    _, draft = api("GET", f"/processes/{pid}/draft")
    assert 'name="Urlaub neu"' in draft and 'name="Holiday request"' not in draft, draft[:800]


def user_flow(page: Page):
    page.goto(BASE + "/#processes")
    expect(page.locator("#user")).to_have_text("bob")
    expect(page.locator('.menu-item[data-view="roles"]')).to_be_hidden()
    expect(page.locator("#new-process")).to_be_hidden()
    page.click(".process-item")
    expect(page.locator("#viewer")).to_be_visible()
    expect(page.locator("#modeler")).to_be_hidden()
    expect(page.locator("#deploy")).to_be_hidden()
    # Without the right to edit, there is no draft to choose.
    expect(page.locator("#view-draft-option")).to_be_hidden()
    expect(page.locator("#view-latest")).to_be_checked()
    print("user versions:", page.locator("#version-switch").inner_text(), page.locator("#version-history option").all_inner_texts())
    page.screenshot(path=f"{OUT}/5-user-view.png")


with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    page = browser.new_page(viewport={"width": 1400, "height": 850})
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    {"admin": admin_flow, "user": user_flow}[PHASE](page)
    browser.close()
    assert not errors, errors
print(f"E2E {PHASE} OK")
