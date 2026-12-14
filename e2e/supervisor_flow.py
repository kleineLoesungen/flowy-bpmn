"""Admin sets a supervisor; a user names deputies on the page "Vertretung"."""
import os
import datetime
import json
import subprocess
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
DIRECTORY = "http://localhost:8081"


def preview(user, admin, roles):
    subprocess.run([f"{HERE}/preview.sh", user, admin, roles], check=True)


def internal(path):
    with urllib.request.urlopen(f"{DIRECTORY}{path}") as response:
        return json.load(response)


def day(offset):
    return (datetime.date.today() + datetime.timedelta(days=offset)).isoformat()


with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    errors = []

    # Admin: Bob's supervisor is Dev.
    preview("root", "true", "everyone")
    page = browser.new_page(viewport={"width": 1300, "height": 800})
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE + "/#processes")
    go(page, "roles")
    page.fill("#user-search", "Bob")
    page.locator(".user-item", has_text="Bob").click()
    page.click("#user-supervisor")
    options = page.locator("#" + page.locator("#user-supervisor").get_attribute("aria-controls") + " [role=option]").all_inner_texts()
    assert not any(o.startswith("Bob") for o in options) and any(o.startswith("Dev") for o in options), options
    pick(page, "#user-supervisor", "Dev")
    expect(page.locator("#roles-notice")).to_have_text("Vorgesetzter von Bob gespeichert.")
    assert internal("/internal/users/bob")["supervisorId"] == "dev"
    expect(page.locator("#user-supervisor")).to_have_value("Dev")
    page.screenshot(path=f"{HERE}/12-supervisor.png")
    page.close()

    # Bob: sees his supervisor and names deputies.
    preview("bob", "false", "everyone")
    page = browser.new_page(viewport={"width": 1300, "height": 800})
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE + "/#processes")
    expect(page.locator('.menu-item[data-view="roles"]')).to_be_hidden()
    go(page, "deputies")
    expect(page.locator("#supervisor-info")).to_have_text("Dein Vorgesetzter: Dev")
    expect(page.locator("#deputy-list")).to_have_text("Keine Vertretung eingetragen.")
    persons = picker_options(page, "#deputy-person")
    assert "Bob" not in " ".join(persons) and any(p.startswith("Dev") for p in persons), persons

    # Today only: running now.
    pick(page, "#deputy-person", "Dev")
    page.fill("#deputy-from", day(0))
    page.fill("#deputy-until", day(0))
    page.click("#new-deputy-form button[type=submit]")
    expect(page.locator("#deputies-notice")).to_have_text("Dev ist als Vertretung eingetragen.")
    expect(page.locator(".deputy-item")).to_have_count(1)
    expect(page.locator(".deputy-item")).to_contain_text("läuft gerade")
    assert internal("/internal/users/bob/deputies") == ["dev"]

    # Later period: listed, not active yet.
    page.fill("#deputy-from", day(10))
    page.fill("#deputy-until", day(12))
    page.click("#new-deputy-form button[type=submit]")
    expect(page.locator(".deputy-item")).to_have_count(2)
    expect(page.locator(".deputy-item").nth(1)).not_to_contain_text("läuft gerade")

    # End before start.
    page.fill("#deputy-from", day(5))
    page.fill("#deputy-until", day(3))
    page.click("#new-deputy-form button[type=submit]")
    expect(page.locator("#deputies-notice")).to_have_text("Das Ende darf nicht vor dem Beginn liegen.")
    page.screenshot(path=f"{HERE}/13-deputies.png")

    # Remove the running one.
    page.locator(".deputy-item").first.get_by_role("button", name="Vertretung durch Dev entfernen").click()
    expect(page.locator("#deputies-notice")).to_have_text("Vertretung durch Dev entfernt.")
    expect(page.locator(".deputy-item")).to_have_count(1)
    assert internal("/internal/users/bob/deputies") == []

    # Back to processes still works.
    go(page, "processes")
    expect(page.locator("#view-processes")).to_be_visible()
    browser.close()
    assert not errors, errors
print("SUPERVISOR OK")
