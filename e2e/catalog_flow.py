"""Element catalog: add elements, pick them for tasks, filter processes, rename as admin."""
import os
import subprocess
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


def go(page, view):
    """Opens a view from the bottom bar, or from "Mehr"."""
    if view in ("elements", "deputies", "roles"):
        page.click('#app-nav button[data-view="more"]')
        page.click(f'.menu-item[data-view="{view}"]')
    else:
        page.click(f'#app-nav button[data-view="{view}"]')


BASE = "http://localhost:4173"
NAME = f"Urlaub {int(time.time())}"


def preview(user, admin, roles):
    subprocess.run([f"{HERE}/preview.sh", user, admin, roles], check=True)


with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    errors = []

    preview("dev", "false", "everyone,antragsteller")
    page = browser.new_page(viewport={"width": 1300, "height": 800})
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE + "/#processes")

    # Catalog page: add an element; the key follows the name.
    go(page, "elements")
    expect(page.locator("#element-list")).to_have_text("Der Katalog ist noch leer.")
    page.fill("#catalog-name", "Antrag prüfen")
    expect(page.locator("#catalog-key")).to_have_value("antrag-pruefen")
    page.fill("#catalog-description", "Vollständigkeit prüfen")
    page.click("#new-catalog-element-form button[type=submit]")
    expect(page.locator("#elements-notice")).to_have_text("Element „Antrag prüfen“ angelegt.")
    expect(page.locator(".element-item")).to_have_count(1)
    expect(page.locator(".element-item")).to_contain_text("in 0 Prozessen")

    # A process with a task in the owner's lane.
    go(page, "processes")
    page.click("#new-process")
    page.fill("#new-process-name", NAME)
    page.click("#new-process-form button[type=submit]")
    lane = page.locator('#modeler [data-element-id="Lane_1"]')
    expect(lane).to_be_visible()
    box = lane.bounding_box()
    page.locator('.djs-palette .entry[data-action="create.task"]').click()
    page.mouse.move(box["x"] + box["width"] * 0.55, box["y"] + box["height"] / 2, steps=5)
    page.mouse.click(box["x"] + box["width"] * 0.6, box["y"] + box["height"] / 2)
    page.keyboard.press("Escape")
    task = page.locator("#modeler .djs-shape[data-element-id^='Activity_']").first
    task.click()
    expect(page.locator("#task-bar")).to_be_visible()
    expect(page.locator("#lane-bar")).to_be_hidden()
    expect(page.locator("#task-element")).to_have_value("")

    # Pick from the catalog: the task shows the element's name.
    pick(page, "#task-element", "Antrag prüfen")
    expect(task).to_contain_text("Antrag prüfen")

    # The exception: a new element, created and assigned in one go.
    page.click("#new-element")
    page.fill("#new-element-name", "Antrag stellen")
    page.click("#new-element-form button[type=submit]")
    expect(page.locator("#notice")).to_have_text("Element „Antrag stellen“ angelegt und der Aufgabe zugeordnet.")
    expect(task).to_contain_text("Antrag stellen")
    expect(page.locator("#task-element")).to_have_value("Antrag stellen")
    page.screenshot(path=f"{HERE}/15-task-element.png")

    page.keyboard.press("Control+s")
    expect(page.locator("#status")).to_contain_text("Gespeichert")
    pid = page.evaluate(f"fetch('/api/store/processes').then(r => r.json()).then(l => l.find(p => p.name === {NAME!r}).id)")
    draft = urllib.request.urlopen(f"{BASE}/api/store/processes/{pid}/draft").read().decode()
    assert 'flowy:element="antrag-stellen"' in draft, draft[:800]

    # Clicking a lane shows the lane picker instead.
    lane.click(position={"x": 15, "y": lane.bounding_box()["height"] / 2})
    expect(page.locator("#lane-bar")).to_be_visible()
    expect(page.locator("#task-bar")).to_be_hidden()

    # Filters in the sidebar.
    item = page.locator(".process-item", has_text=NAME)
    # No element filter any more: the text search also finds element names.
    expect(page.locator("#filter-element")).to_have_count(0)
    page.fill("#process-search", "antrag stellen")
    expect(item).to_have_count(1)
    page.fill("#process-search", "antrag prüfen")
    expect(item).to_have_count(0)
    page.fill("#process-search", "")
    pick(page, "#filter-role", "Antragsteller")
    expect(item).to_have_count(1)
    pick(page, "#filter-role", "Alle Rollen")
    page.fill("#process-search", "gibt es nicht")
    expect(page.locator("#process-list")).to_have_text("Kein Prozess passt zum Filter.")
    page.fill("#process-search", "")
    expect(item).to_have_count(1)
    page.screenshot(path=f"{HERE}/16-filters.png")
    page.close()

    # Admin renames an element; the key stays.
    preview("root", "true", "everyone")
    page = browser.new_page(viewport={"width": 1300, "height": 800})
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE + "/#processes")
    go(page, "elements")
    expect(page.locator(".element-item")).to_have_count(2)
    expect(page.locator(".element-item", has_text="antrag-stellen")).to_contain_text("in 1 Prozess")
    rename = page.get_by_label("Name von antrag-stellen")
    rename.fill("Urlaubsantrag stellen")
    rename.press("Tab")
    expect(page.locator("#elements-notice")).to_have_text("Element „Urlaubsantrag stellen“ gespeichert.")
    page.fill("#catalog-search", "vollständig")
    expect(page.locator(".element-item")).to_have_count(1)
    page.screenshot(path=f"{HERE}/17-catalog.png")
    browser.close()
    assert not errors, errors
print("CATALOG OK")
