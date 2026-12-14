"""#83: a flow's description, discarding a draft, naming and renaming instances, the link back to the flow."""
import os
import json
import time
import urllib.request

from playwright.sync_api import expect, sync_playwright

# Paths relative to this folder; CHROME picks a browser, otherwise Playwright's own.
HERE = os.path.dirname(os.path.abspath(__file__))
# Playwright's headless shell always denies notifications, so without $CHROME the full Chromium runs.
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}

BASE = "http://localhost:4173"
DEV = {"x-user-id": "dev", "x-user-name": "Dev", "x-user-roles": "everyone,antragsteller"}


def call(method, url, body=None, content_type="application/json"):
    data = None if body is None else (body if isinstance(body, bytes) else json.dumps(body).encode())
    request = urllib.request.Request(url, data=data, method=method, headers={**DEV, "content-type": content_type})
    text = urllib.request.urlopen(request).read()
    return json.loads(text) if text else None


FLOW = f"Urlaub {int(time.time())}"
call("POST", "http://localhost:8080/elements", {"key": "antrag-stellen", "name": "Antrag stellen"})
process = call("POST", "http://localhost:8080/processes", {"name": FLOW, "ownerRole": "antragsteller"})
xml = open(f"{HERE}/leave.bpmn").read()
call("PUT", f"http://localhost:8080/processes/{process['id']}/draft", xml.encode(), content_type="application/xml")
call("POST", f"http://localhost:8080/processes/{process['id']}/versions")
# A changed draft to throw away.
changed = xml.replace('name="Inform payroll"', 'name="Lohnbuchhaltung informieren"')
call("PUT", f"http://localhost:8080/processes/{process['id']}/draft", changed.encode(), content_type="application/xml")

with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    errors = []
    page = browser.new_page(viewport={"width": 1400, "height": 1000})
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE + "/#processes")
    page.locator(".process-item", has_text=FLOW).click()

    # 1. Description: kept in the settings, shown in the head and in the list.
    page.click("#flow-settings-toggle")
    page.fill("#description-input", "Urlaub beantragen und freigeben lassen.")
    page.locator("#description-form button[type=submit]").click()
    expect(page.locator("#notice")).to_contain_text("Beschreibung gespeichert")
    expect(page.locator("#process-description")).to_have_text("Urlaub beantragen und freigeben lassen.")
    expect(page.locator(".process-item", has_text=FLOW).locator(".process-description")).to_have_text(
        "Urlaub beantragen und freigeben lassen."
    )
    page.click("#flow-settings-toggle")

    # 2. Discard: the changed draft goes back to the latest version after asking.
    expect(page.locator("#modeler")).to_contain_text("Lohnbuchhaltung informieren")
    discard = page.locator("#discard")
    expect(discard).to_be_visible()
    page.once("dialog", lambda dialog: dialog.accept())
    discard.click()
    expect(page.locator("#notice")).to_contain_text("Entwurf verworfen")
    expect(page.locator("#modeler")).to_contain_text("Inform payroll")
    expect(page.locator("#modeler")).not_to_contain_text("Lohnbuchhaltung informieren")
    expect(discard).to_be_hidden()

    # 3. Start with a name of one's own; the default shows as placeholder.
    page.click("#start-instance")
    name = page.locator("#start-name")
    expect(name).to_be_visible()
    today = time.strftime("%d.%m.%Y")
    # The preview signs in without a name, so the id stands in.
    expect(name).to_have_attribute("placeholder", f"{FLOW} - dev {today}")
    name.fill("Urlaub Ostern")
    page.click("#start-confirm")
    page.wait_for_url("**/#tasks*")

    # 4. The instance carries the name, links to its flow and can be renamed.
    page.goto(BASE + "/#instances")
    item = page.locator(".instance-item", has_text="Urlaub Ostern")
    expect(item).to_contain_text(FLOW)
    item.get_by_role("link").first.click()
    expect(page.locator("#instance-title")).to_have_text("Urlaub Ostern")
    page.click("#instance-rename")
    page.fill("#instance-rename-input", "Urlaub Pfingsten")
    page.locator("#instance-rename-form button[type=submit]").click()
    expect(page.locator("#instance-title")).to_have_text("Urlaub Pfingsten")
    expect(page.locator("#instance-history")).to_contain_text("hat „Urlaub Ostern“ in „Urlaub Pfingsten“ umbenannt")
    page.screenshot(path=f"{HERE}/83-instance.png")
    page.locator("#instance-flow-link a").click()
    expect(page.locator("#process-name")).to_have_text(FLOW)

    browser.close()
    assert not errors, errors
print("FLOWS AND INSTANCES OK")
