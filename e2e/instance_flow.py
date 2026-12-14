"""The instance view: coloured diagram, open tasks, history with comment and choice."""
import os
import json
import re
import subprocess
import urllib.request

from playwright.sync_api import expect, sync_playwright

# Paths relative to this folder; CHROME picks a browser, otherwise Playwright's own.
HERE = os.path.dirname(os.path.abspath(__file__))
# Playwright's headless shell always denies notifications, so without $CHROME the full Chromium runs.
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}

BASE = "http://localhost:4173"
ENGINE = "http://localhost:8082"
DEV = {"x-user-id": "dev", "x-user-name": "Dev", "x-user-roles": "everyone,antragsteller"}
BOSS = {"x-user-id": "boss", "x-user-name": "Boss", "x-user-roles": "everyone"}


def engine(method, path, body=None, headers=DEV):
    request = urllib.request.Request(
        f"{ENGINE}{path}", method=method, data=json.dumps(body).encode() if body is not None else None,
        headers={**headers, "content-type": "application/json"},
    )
    with urllib.request.urlopen(request) as response:
        return json.load(response)


def marker(page, element_id):
    return page.locator(f'#instance-diagram [data-element-id="{element_id}"]').first.get_attribute("class")


process_id = json.loads(open("/tmp/process_id").read())
instance = engine("POST", "/instances", {"processId": process_id})
request = [t for t in engine("GET", "/tasks") if t["instanceId"] == instance["id"]][0]
engine("POST", f"/tasks/{request['id']}/complete", {"comment": "Bitte bis Freitag"})
review = [t for t in engine("GET", "/tasks", headers=BOSS) if t["instanceId"] == instance["id"]][0]
gateway = review["decisions"][0]["gateway"]
yes = [o["flow"] for o in review["decisions"][0]["options"] if o["name"] == "yes"][0]
engine("POST", f"/tasks/{review['id']}/complete", {"choices": {gateway: yes}, "comment": "Passt."}, BOSS)

subprocess.run([f"{HERE}/preview.sh", "dev", "false", "everyone,antragsteller"], check=True)
with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    errors = []
    for label, size, mobile in [("desk", {"width": 1300, "height": 900}, False), ("phone", {"width": 390, "height": 844}, True)]:
        page = browser.new_page(viewport=size, is_mobile=mobile, has_touch=mobile)
        page.on("pageerror", lambda error: errors.append(str(error)))
        # From the list: the newest of my instances is this one.
        page.goto(BASE + "/#instances")
        page.locator(".instance-item").first.get_by_role("link", name="Vorgang ansehen").click()
        expect(page.locator("#view-instance")).to_be_visible()
        expect(page.locator("#app-nav button[data-view=instances]")).to_have_attribute("aria-current", "page")
        expect(page.locator("#instance-title")).to_have_text(re.compile(r"^Urlaubsantrag - "))
        expect(page.locator("#instance-state")).to_have_text("läuft")
        expect(page.locator('#instance-diagram [data-element-id="Request"]')).to_be_visible()
        assert "flowy-done" in marker(page, "Request"), marker(page, "Request")
        assert "flowy-done" in marker(page, "Review"), marker(page, "Review")
        assert "flowy-active" in marker(page, "Calendar"), marker(page, "Calendar")
        assert "flowy-active" in marker(page, "Payroll"), marker(page, "Payroll")
        assert "flowy-todo" in marker(page, "Approved"), marker(page, "Approved")
        assert "flowy-todo" in marker(page, "Rejected"), marker(page, "Rejected")
        expect(page.locator("#instance-open li")).to_have_count(2)
        history = page.locator("#instance-history")
        expect(history).to_contain_text("Dev hat den Vorgang gestartet.")
        expect(history.locator(".history-comment").first).to_have_text("Bitte bis Freitag")
        expect(history).to_contain_text("Boss hat „Review request“ erledigt")
        expect(history).to_contain_text("Approved?: yes")
        page.screenshot(path=f"{HERE}/24-instance-{label}.png", full_page=True)
        page.locator("#view-instance .back").click()
        expect(page.locator("#view-instances")).to_be_visible()
        page.close()

    # From a task card, as Boss would open his.
    subprocess.run([f"{HERE}/preview.sh", "boss", "false", "everyone"], check=True)
    page = browser.new_page(viewport={"width": 1300, "height": 900})
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE)
    page.locator(".task-card").first.get_by_role("link", name="Vorgang ansehen").click()
    expect(page.locator("#view-instance")).to_be_visible()
    expect(page.locator("#instance-title")).to_have_text(re.compile(r"^Urlaubsantrag - "))
    browser.close()
    assert not errors, errors
print("INSTANCE VIEW OK")
