"""#41: whoever started withdraws (with reason); others don't see the button; an admin cancels."""
import os
import json
import subprocess
import urllib.request

from playwright.sync_api import expect, sync_playwright

# Paths relative to this folder; CHROME picks a browser, otherwise Playwright's own.
HERE = os.path.dirname(os.path.abspath(__file__))
# Playwright's headless shell always denies notifications, so without $CHROME the full Chromium runs.
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}

BASE = "http://localhost:4173"
PID = json.load(open("/tmp/process_id"))


def start(user, roles):
    request = urllib.request.Request(
        "http://localhost:8082/instances", data=json.dumps({"processId": PID}).encode(), method="POST",
        headers={"x-user-id": user, "x-user-name": user.title(), "x-user-roles": roles, "content-type": "application/json"})
    return json.load(urllib.request.urlopen(request))["id"]


first = start("dev", "everyone,antragsteller")
second = start("dev", "everyone,antragsteller")
with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    errors = []
    subprocess.run([f"{HERE}/preview.sh", "dev", "false", "everyone,antragsteller"], check=True)
    page = browser.new_page(viewport={"width": 390, "height": 844}, is_mobile=True)
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(f"{BASE}/#instance?id={first}")
    expect(page.locator("#instance-end")).to_have_text("Zurückziehen")
    page.click("#instance-end")
    expect(page.locator("#instance-end-form")).to_be_visible()
    page.fill("#instance-end-comment", "Urlaub fällt aus")
    page.screenshot(path=f"{HERE}/40-withdraw-form.png", full_page=True)
    page.click("#instance-end-confirm")
    expect(page.locator("#instance-notice")).to_have_text("Vorgang zurückgezogen.")
    expect(page.locator("#instance-state")).to_contain_text("zurückgezogen am")
    expect(page.locator("#instance-end")).to_be_hidden()
    expect(page.locator(".history-withdrawn")).to_contain_text("hat den Vorgang zurückgezogen.")
    expect(page.locator(".history-withdrawn")).to_contain_text("Urlaub fällt aus")
    expect(page.locator(".history-withdrawn")).to_contain_text("Offen waren:")
    expect(page.locator("#instance-open")).to_contain_text("beendet")
    page.screenshot(path=f"{HERE}/41-withdrawn.png", full_page=True)
    # The task of the withdrawn instance is gone; the list shows the status.
    page.goto(f"{BASE}/#instances")
    expect(page.locator(".instance-item .badge-ended").first).to_have_text("zurückgezogen")
    page.close()

    # Someone without rights sees no button; an admin cancels.
    subprocess.run([f"{HERE}/preview.sh", "hanna", "false", "everyone"], check=True)
    page = browser.new_page()
    page.goto(f"{BASE}/#instance?id={second}")
    expect(page.locator("#instance-notice")).to_be_visible()
    expect(page.locator("#instance-end")).to_be_hidden()
    page.close()
    subprocess.run([f"{HERE}/preview.sh", "root", "true", "everyone"], check=True)
    page = browser.new_page()
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(f"{BASE}/#instance?id={second}")
    expect(page.locator("#instance-end")).to_have_text("Vorgang abbrechen")
    page.click("#instance-end")
    page.click("#instance-end-confirm")
    expect(page.locator("#instance-state")).to_contain_text("abgebrochen am")
    expect(page.locator(".history-cancelled")).to_contain_text("hat den Vorgang abgebrochen.")
    browser.close()
    assert not errors, errors
print("WITHDRAW OK")
