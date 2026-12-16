"""#78 Languages: flowy follows the browser's language until a person picks one
under Mehr → Darstellung; the pick is kept in the directory and wins in any
browser, and "Automatic" follows the browser again."""
import json
import os
import subprocess
import urllib.request

from playwright.sync_api import expect, sync_playwright

HERE = os.path.dirname(os.path.abspath(__file__))
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}
BASE = "http://localhost:4173"
DIRECTORY = "http://localhost:8081"


def picked():
    request = urllib.request.Request(f"{DIRECTORY}/directory/me", headers={"x-user-id": "bob"})
    with urllib.request.urlopen(request) as response:
        return json.loads(response.read())["language"]


def nav(page, view):
    return page.locator(f'nav button[data-view="{view}"]').first


def pick(page, label):
    """Picks a language under Mehr → Darstellung; flowy reloads in it."""
    page.goto(f"{BASE}/#appearance")
    page.locator("#language-list label", has_text=label).click()
    page.wait_for_load_state("load")


def in_english(page):
    expect(nav(page, "tasks")).to_contain_text("Tasks")
    assert page.evaluate("document.documentElement.lang") == "en"


def in_german(page):
    expect(nav(page, "tasks")).to_contain_text("Aufgaben")
    assert page.evaluate("document.documentElement.lang") == "de"


def main():
    subprocess.run([f"{HERE}/preview.sh", "bob", "false", "everyone"], check=True)
    with sync_playwright() as p:
        browser = p.chromium.launch(**CHROME)
        english = browser.new_context(locale="en-US", viewport={"width": 1280, "height": 800}).new_page()

        # Without a pick, the browser's language counts.
        english.goto(f"{BASE}/#appearance")
        in_english(english)
        expect(english.locator("#view-appearance h3").first).to_have_text("Language")
        expect(english.locator("#language-list input[value=auto]")).to_be_checked()
        assert picked() is None
        english.screenshot(path=f"{HERE}/160-language-auto-en.png")

        # A pick wins over the browser and is kept in the directory.
        pick(english, "Deutsch")
        in_german(english)
        assert picked() == "de"
        english.goto(f"{BASE}/#appearance")
        expect(english.locator("#language-list input[value=de]")).to_be_checked()
        english.screenshot(path=f"{HERE}/161-language-de.png")

        # The same person in a German browser who picked English sees English.
        german = browser.new_context(locale="de-DE", viewport={"width": 390, "height": 844}).new_page()
        pick(german, "English")
        in_english(german)
        assert picked() == "en"
        german.goto(f"{BASE}/#more")
        expect(german.locator('.menu-item[data-view="appearance"]')).to_contain_text("Your language and main colour")
        german.screenshot(path=f"{HERE}/162-language-en-phone.png")

        # "Automatic" follows the browser again.
        pick(german, "Automatisch" if german.evaluate("document.documentElement.lang") == "de" else "Automatic")
        in_german(german)
        assert picked() is None
        browser.close()
    print("LANGUAGE OK")


main()
