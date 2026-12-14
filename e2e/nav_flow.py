"""#61: back links return exactly where one came from; #60: tags filter the flow list."""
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
DEV = {"x-user-id": "dev", "x-user-name": "Dev", "x-user-roles": "everyone,antragsteller"}


def call(method, url, body=None, content_type="application/json"):
    data = None if body is None else (body if isinstance(body, bytes) else json.dumps(body).encode())
    request = urllib.request.Request(url, data=data, method=method, headers={**DEV, "content-type": content_type})
    text = urllib.request.urlopen(request).read()
    return json.loads(text) if text else None


subprocess.run([f"{HERE}/preview.sh", "dev", "false", "everyone,antragsteller"], check=True)
call("POST", "http://localhost:8080/elements", {"key": "antrag-stellen", "name": "Antrag stellen"})
xml = open(f"{HERE}/leave.bpmn").read().encode()
ids = []
for name in ["Urlaub", "Reisekosten", "Laptop"]:
    process = call("POST", "http://localhost:8080/processes", {"name": name, "ownerRole": "antragsteller"})
    call("PUT", f"http://localhost:8080/processes/{process['id']}/draft", xml, content_type="application/xml")
    call("POST", f"http://localhost:8080/processes/{process['id']}/versions")
    ids.append(process["id"])
# Enough tasks that the list scrolls.
for _ in range(14):
    call("POST", "http://localhost:8082/instances", {"processId": ids[0]})
# A deleted role is no filter option (it is in the trash, no flow uses it).
ADMIN = {"x-user-id": "root", "x-user-admin": "true", "content-type": "application/json"}
for method, url, body in [
    ("POST", "http://localhost:8081/directory/roles", {"key": "alt", "name": "Alte Rolle"}),
    ("DELETE", "http://localhost:8081/directory/roles/alt", None),
]:
    urllib.request.urlopen(urllib.request.Request(
        url, data=None if body is None else json.dumps(body).encode(), method=method, headers=ADMIN))

with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    errors = []
    page = browser.new_page(viewport={"width": 1300, "height": 700})
    page.on("pageerror", lambda error: errors.append(str(error)))

    # 1. Tasks → instance → back: to the tasks, scrolled as before.
    page.goto(BASE + "/#tasks")
    expect(page.locator(".task-card")).to_have_count(14)
    tasks = page.locator("#view-tasks")
    tasks.evaluate("element => element.scrollTop = 900")
    scrolled = tasks.evaluate("element => element.scrollTop")
    assert scrolled > 500, scrolled
    link = page.locator(".task-card").nth(8).get_by_role("link", name="Vorgang ansehen")
    link.scroll_into_view_if_needed()
    scrolled = tasks.evaluate("element => element.scrollTop")
    link.click()
    back = page.locator("#view-instance button.back")
    expect(back).to_have_text("← Aufgaben")
    back.click()
    expect(page).to_have_url(BASE + "/#tasks")
    expect(page.locator(".task-card")).to_have_count(14)
    page.wait_for_function("() => Math.abs(document.querySelector('#view-tasks').scrollTop - %d) < 5" % scrolled)

    # The browser's back button works the same way.
    link = page.locator(".task-card").nth(3).get_by_role("link", name="Vorgang ansehen")
    link.scroll_into_view_if_needed()
    scrolled = tasks.evaluate("element => element.scrollTop")
    link.click()
    expect(back).to_have_text("← Aufgaben")
    page.go_back()
    page.wait_for_function("() => Math.abs(document.querySelector('#view-tasks').scrollTop - %d) < 5" % scrolled)

    # From the instance list with a search, back keeps the search.
    page.goto(BASE + "/#instances")
    page.fill("#instance-search", "Urlaub")
    page.locator("#view-instances .instance-link").first.click()
    expect(back).to_have_text("← Vorgänge")
    back.click()
    expect(page).to_have_url(BASE + "/#instances")
    expect(page.locator("#instance-search")).to_have_value("Urlaub")

    # Opened directly, the back button keeps its default.
    page.goto(BASE + "/#instance?id=" + call("GET", "http://localhost:8082/instances?limit=1")["items"][0]["id"])
    page.reload()
    expect(back).to_have_text("← Vorgänge")

    # 2. Tags: added from the settings of a flow, the list filters by all chosen.
    page.goto(BASE + "/#processes")
    page.locator(".process-item", has_text="Urlaub").click()
    page.click("#flow-settings-toggle")
    tag_input = page.locator("#flow-tags input")

    def add_tag(name, new):
        tag_input.click()
        tag_input.fill(name)
        listbox = tag_input.get_attribute("aria-controls")
        label = f"„{name}“ als neuen Tag anlegen" if new else name
        page.locator(f"#{listbox} [role=option]").filter(has=page.get_by_text(label, exact=True)).first.click()
        expect(page.locator("#notice")).to_have_text("Tags gespeichert.")

    add_tag("HR", new=True)
    add_tag("Wichtig", new=True)
    expect(page.locator("#flow-tags .tag-chip")).to_have_count(2)
    page.locator(".process-item", has_text="Reisekosten").click()
    page.click("#flow-settings-toggle")
    add_tag("HR", new=False)
    expect(page.locator(".process-item", has_text="Urlaub").locator(".tag-chip")).to_have_count(2)
    page.screenshot(path=f"{HERE}/95-tags.png")

    page.locator(".process-item", has_text="Laptop").click()
    page.click("#flow-settings-toggle")
    add_tag("Extern", new=True)

    filter_input = page.locator("#filter-tags input")

    def filter_by(name):
        filter_input.click()
        filter_input.fill(name)
        listbox = filter_input.get_attribute("aria-controls")
        page.locator(f"#{listbox} [role=option]").filter(has=page.get_by_text(name, exact=True)).first.click()

    filter_by("HR")
    expect(page.locator(".process-item")).to_have_count(2)
    # The list stays open for the next tag and offers only tags that still find a flow.
    listbox = page.locator("#" + filter_input.get_attribute("aria-controls"))
    expect(listbox).to_be_visible()
    expect(listbox.get_by_role("option")).to_have_text(["Wichtig"])
    filter_by("Wichtig")
    expect(page.locator(".process-item")).to_have_count(1)
    expect(page.locator(".process-item")).to_contain_text("Urlaub")
    page.locator("#filter-tags").get_by_role("button", name="Tag HR entfernen").click()
    expect(page.locator(".process-item")).to_have_count(1)
    page.locator("#filter-tags").get_by_role("button", name="Tag Wichtig entfernen").click()
    expect(page.locator(".process-item")).to_have_count(3)

    # 3. Role filter: no deleted roles, no roles without a flow; a chosen role
    # is replaced by typing, without deleting it first.
    role_input = page.locator("#filter-role")
    role_list = page.locator("#" + role_input.get_attribute("aria-controls"))
    role_input.click()
    expect(role_list.get_by_role("option")).to_have_count(2)  # Alle Rollen, Antragsteller
    expect(role_list).not_to_contain_text("Alte Rolle")
    expect(role_list).not_to_contain_text("Vorgesetzte")
    role_list.get_by_role("option").filter(has=page.get_by_text("Antragsteller", exact=True)).click()
    expect(role_input).to_have_value("Antragsteller")
    role_input.click()  # still focused: the click opens the list again
    expect(role_list).to_be_visible()
    expect(role_input).to_have_value("")
    expect(role_input).to_have_attribute("placeholder", "Antragsteller")
    role_input.press_sequentially("Alle")
    role_input.press("Enter")
    expect(role_input).to_have_value("Alle Rollen")
    expect(page.locator(".process-item")).to_have_count(3)
    browser.close()
    assert not errors, errors
print("NAV OK")
