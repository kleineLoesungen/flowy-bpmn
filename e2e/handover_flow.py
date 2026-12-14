"""Hands a process over to another role, then checks what an outsider sees."""
import os
import subprocess
import sys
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
NAME = f"Übergabe {int(time.time())}"


def preview(user, admin, roles):
    subprocess.run([f"{HERE}/preview.sh", user, admin, roles], check=True)


with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    errors = []

    preview("dev", "false", "everyone,antragsteller,vorgesetzte")
    page = browser.new_page(viewport={"width": 1300, "height": 800})
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE + "/#processes")
    page.click("#new-process")
    pick(page, "#new-process-owner", "Antragsteller")
    page.fill("#new-process-name", NAME)
    page.click("#new-process-form button[type=submit]")
    expect(page.locator("#owner-label")).to_have_text("Besitzer: Antragsteller")
    page.click("#flow-settings-toggle")
    expect(page.locator("#owner-field")).to_be_visible()
    expect(page.locator("#owner-select")).to_have_value("Antragsteller")
    options = picker_options(page, "#owner-select")
    assert sorted(options) == ["Antragsteller", "Vorgesetzte"], options
    page.keyboard.press("Escape")

    pick(page, "#owner-select", "Vorgesetzte")
    expect(page.locator("#notice")).to_have_text(f"„{NAME}“ gehört jetzt der Rolle „Vorgesetzte“.")
    page.screenshot(path=f"{HERE}/11-handover.png")

    page.reload()
    page.locator(".process-item", has_text=NAME).click()
    expect(page.locator("#owner-select")).to_have_value("Vorgesetzte")
    page.close()

    # Someone without the owner role sees the owner as text only.
    preview("bob", "false", "everyone")
    page = browser.new_page(viewport={"width": 1300, "height": 800})
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE + "/#processes")
    page.locator(".process-item", has_text=NAME).click()
    expect(page.locator("#owner-label")).to_have_text("Besitzer: Vorgesetzte")
    expect(page.locator("#flow-settings-toggle")).to_be_hidden()
    expect(page.locator("#owner-field")).to_be_hidden()
    page.close()

    # An admin may hand it to any role, also one they are not in.
    preview("root", "true", "everyone")
    page = browser.new_page(viewport={"width": 1300, "height": 800})
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE + "/#processes")
    page.locator(".process-item", has_text=NAME).click()
    page.click("#flow-settings-toggle")
    pick(page, "#owner-select", "Antragsteller")
    expect(page.locator("#notice")).to_contain_text("Antragsteller")
    expect(page.locator("#owner-select")).to_have_value("Antragsteller")
    browser.close()
    assert not errors, errors
print("HANDOVER OK")
