"""Checks that the editor offers only supported elements and a names-only process list."""
import os
import time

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


def go(page, view):
    """Opens a view from the bottom bar, or from "Mehr"."""
    if view in ("elements", "deputies", "roles"):
        page.click('#app-nav button[data-view="more"]')
        page.click(f'.menu-item[data-view="{view}"]')
    else:
        page.click(f'#app-nav button[data-view="{view}"]')


BASE = "http://localhost:4173"
NAME = f"Urlaubsantrag {int(time.time())}"


def entry_actions(page, selector):
    return sorted(page.locator(selector).evaluate_all("els => els.map(e => e.dataset.action || e.dataset.id)"))


with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    page = browser.new_page(viewport={"width": 1660, "height": 800})
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE + "/#processes")
    page.click("#new-process")
    page.fill("#new-process-name", NAME)
    page.click("#new-process-form button[type=submit]")
    expect(page.locator("#modeler .djs-element").first).to_be_visible()

    # Process list: only the name.
    item = page.locator(".process-item", has_text=NAME)
    expect(item).to_have_count(1)
    assert item.inner_text().strip() == NAME, item.inner_text()

    palette = entry_actions(page, ".djs-palette .entry")
    print("palette:", palette)
    assert palette == sorted([
        "hand-tool", "lasso-tool", "space-tool", "global-connect-tool",
        "create.start-event", "create.end-event", "create.task", "create.exclusive-gateway",
    ]), palette

    # Context pad of the start event.
    page.locator('#modeler [data-element-id="StartEvent_1"]').click()
    pad = entry_actions(page, ".djs-context-pad .entry")
    print("context pad (start):", pad)
    assert set(pad) <= {"append.end-event", "append.gateway", "append.append-task",
                        "append.text-annotation", "connect", "replace", "delete"}, pad

    # Append a task, open the wrench: only task types, no loop markers.
    page.locator('.djs-context-pad .entry[data-action="append.append-task"]').click()
    page.keyboard.type("Antrag ausfüllen")
    page.mouse.click(1150, 700)
    task = page.locator("#modeler .djs-shape[data-element-id^='Activity_']").first
    task.click()
    page.locator('.djs-context-pad .entry[data-action="replace"]').click()
    replace = entry_actions(page, ".djs-popup .entry")
    print("replace (task):", replace)
    # Tasks of people, and since #38 the automatic ones.
    assert set(replace) <= {
        "replace-with-task", "replace-with-user-task", "replace-with-manual-task",
        "replace-with-webhook", "replace-with-mail", "replace-with-document", "replace-with-call",
    }, replace
    assert "replace-with-user-task" in replace, replace
    page.keyboard.press("Escape")
    page.mouse.click(1150, 700)

    # A gateway may only become exclusive or parallel.
    task.click()
    page.locator('.djs-context-pad .entry[data-action="append.gateway"]').click()
    page.mouse.click(1150, 700)
    gateway = page.locator("#modeler .djs-shape[data-element-id^='Gateway_']").first
    gateway.click()
    page.locator('.djs-context-pad .entry[data-action="replace"]').click()
    replace = entry_actions(page, ".djs-popup .entry")
    print("replace (gateway):", replace)
    assert replace == ["replace-with-parallel-gateway"], replace

    page.screenshot(path=f"{HERE}/10-allowed.png")
    browser.close()
    assert not errors, errors
print("ALLOWED ELEMENTS OK")
