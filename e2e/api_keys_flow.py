"""#35 API keys and MCP: create with scopes and expiry, see the key once, use it directly and over MCP, rename, revoke; admins see all."""
import datetime
import json
import os
import subprocess
import urllib.error
import urllib.request

from playwright.sync_api import expect, sync_playwright

HERE = os.path.dirname(os.path.abspath(__file__))
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}
BASE = "http://localhost:4173"


def call(url, headers, method="GET", body=None):
    """Status, headers and JSON of a request straight to a service."""
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(url, data=data, method=method, headers={**headers, "content-type": "application/json"})
    try:
        with urllib.request.urlopen(request) as response:
            text = response.read()
            return response.status, response.headers, json.loads(text) if text else None
    except urllib.error.HTTPError as error:
        text = error.read()
        return error.code, error.headers, json.loads(text) if text else None


def gateway(secret):
    """What Caddy does for a request with a key: verify it, then ask the directory for roles."""
    status, headers, _ = call("http://localhost:8084/internal/verify", {"authorization": f"Bearer {secret}"})
    if status != 204:
        return status, None
    identity = {name: headers[name] for name in ["x-user-id", "x-key-scopes"]}
    _, enriched, _ = call("http://localhost:8081/internal/enrich", identity)
    identity.update({name: enriched[name] for name in ["x-user-roles", "x-user-admin"]})
    return status, identity


def mcp(identity, tool, arguments):
    """Calls an MCP tool as an agent on protocol 2026-07-28 would, through the gateway's identity."""
    message = {
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool, "arguments": arguments, "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
        }},
    }
    headers = {**identity, "accept": "application/json, text/event-stream", "mcp-protocol-version": "2026-07-28",
               "mcp-method": "tools/call", "mcp-name": tool}
    status, _, body = call("http://localhost:8085/mcp", headers, "POST", message)
    assert status == 200, (status, body)
    result = body["result"]
    text = result["content"][0]["text"]
    return result.get("isError", False), (json.loads(text) if not result.get("isError") else text)


def preview(user, admin):
    subprocess.run([f"{HERE}/preview.sh", user, admin, "everyone,antragsteller"], check=True)


def open_keys(page):
    page.goto(BASE + "/#more")
    page.locator(".menu-item", has_text="API-Schlüssel").click()
    expect(page.locator("#view-api-keys h2")).to_have_text("API-Schlüssel")


def create(page, name, scopes, expiry):
    page.locator("#api-key-name").fill(name)
    for scope in scopes:
        page.locator("#api-key-scopes label", has_text=scope).locator("input").check()
    page.locator("#api-key-expiry").select_option(label=expiry)
    page.locator("#new-api-key-form button[type=submit]").click()
    expect(page.locator("#api-key-secret-box")).to_be_visible()
    secret = page.locator("#api-key-secret").inner_text()
    assert secret.startswith("fk_") and len(secret) == 46, secret
    return secret


errors = []
preview("dev", "true")
with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    context = browser.new_context(viewport={"width": 1280, "height": 900}, permissions=["clipboard-read", "clipboard-write"])
    page = context.new_page()
    page.on("pageerror", lambda error: errors.append(str(error)))
    open_keys(page)
    expect(page.locator("#api-key-list")).to_contain_text("Noch keine API-Schlüssel.")

    # Guide and reference are one click away and show this installation's address.
    page.get_by_role("link", name="Anleitung: Skripte und KI-Agenten anbinden").click()
    expect(page.locator("h1")).to_have_text("API und KI-Agenten")
    expect(page.locator("pre").first).to_contain_text(f"{BASE}/api/engine/tasks")
    expect(page.locator("pre", has_text="/mcp").first).to_contain_text(f"{BASE}/mcp")
    outside = []
    page.on("request", lambda request: outside.append(request.url) if not request.url.startswith(("http://localhost", "data:", "blob:")) else None)
    page.get_by_role("link", name="Vorgänge und Aufgaben").click()
    expect(page.locator("#redoc h1").first).to_contain_text("flowy Engine API")
    expect(page.locator("#redoc")).to_contain_text("/tasks/{taskId}/complete")
    expect(page.locator("#redoc")).not_to_contain_text("/internal/")
    page.screenshot(path=f"{HERE}/53-api-reference.png")
    assert not outside, f"the API docs load from outside: {outside}"
    page.go_back()
    page.get_by_role("link", name="← Zurück zu den API-Schlüsseln").click()
    expect(page.locator("#view-api-keys h2")).to_have_text("API-Schlüssel")
    expect(page.locator("#api-key-scopes label", has_text="Lesen").locator("input")).to_be_disabled()
    expect(page.locator("#api-key-scopes label", has_text="Lesen").locator("input")).to_be_checked()
    expect(page.locator("#api-key-scopes label", has_text="Verwalten")).to_be_visible()
    expect(page.locator("#api-keys-all-row")).to_be_visible()

    # Own day: the date field appears and is required.
    page.locator("#api-key-expiry").select_option(label="bis zu einem Tag …")
    expect(page.locator("#api-key-day")).to_be_visible()
    page.locator("#api-key-expiry").select_option(label="30 Tage")
    expect(page.locator("#api-key-day")).to_be_hidden()

    secret = create(page, "Wochenbericht", ["Arbeiten"], "30 Tage")
    expect(page.locator("#api-keys-notice")).to_have_text("API-Schlüssel „Wochenbericht“ erstellt.")
    expect(page.locator("#api-key-mcp")).to_have_text(f"KI-Agenten verbinden sich per MCP mit {BASE}/mcp, mit demselben Header.")
    page.locator("#api-key-copy").click()
    expect(page.locator("#api-key-copy")).to_have_text("Kopiert")
    assert page.evaluate("navigator.clipboard.readText()") == secret
    page.screenshot(path=f"{HERE}/51-api-key-created.png", full_page=True)
    page.locator("#api-key-done").click()
    expect(page.locator("#api-key-secret-box")).to_be_hidden()
    assert secret not in page.content(), "the key is gone from the page"

    last = (datetime.date.today() + datetime.timedelta(days=30)).strftime("%d.%m.%Y")
    item = page.locator(".api-key-item", has_text="Wochenbericht")
    expect(item).to_contain_text(secret[:11] + "…")
    expect(item).to_contain_text("Lesen, Arbeiten")
    expect(item).to_contain_text(f"gültig bis {last}")
    expect(item).to_contain_text("noch nie benutzt")

    # The key works as its scopes say.
    status, identity = gateway(secret)
    assert status == 204 and identity["x-user-id"] == "dev", identity
    assert identity["x-key-scopes"] == "read,work", identity
    assert identity["x-user-admin"] == "false", "admin rights need the scope admin"
    status, _, _ = call("http://localhost:8082/tasks", identity)
    assert status == 200, status
    status, _, body = call("http://localhost:8080/processes", identity, "POST", {"name": "Per Schlüssel", "ownerRole": "antragsteller"})
    assert status == 403 and body["error"] == "scope_missing", (status, body)
    status, _, body = call("http://localhost:8084/keys", identity)
    assert status == 403 and body["error"] == "key_not_allowed", (status, body)

    # Over MCP the same rights hold: reading and working yes, modelling no.
    failed, flows = mcp(identity, "list_flows", {})
    assert not failed and flows == [], flows
    failed, tasks = mcp(identity, "my_tasks", {})
    assert not failed and tasks == [], tasks
    failed, text = mcp(identity, "create_flow", {"name": "Per Agent", "owner_role": "antragsteller"})
    assert failed and text.startswith("403 scope_missing"), text
    failed, text = mcp(identity, "start_instance", {"flow": "gibt-es-nicht"})
    assert failed and "list_flows" in text, text

    page.reload()
    expect(page.locator(".api-key-item", has_text="Wochenbericht")).to_contain_text("zuletzt benutzt")

    # Rename.
    page.once("dialog", lambda dialog: dialog.accept("Bericht am Montag"))
    page.locator(".api-key-item", has_text="Wochenbericht").get_by_role("button", name="Umbenennen: Wochenbericht").click()
    expect(page.locator("#api-keys-notice")).to_have_text("Der Schlüssel heißt jetzt „Bericht am Montag“.")

    agent = create(page, "Agent", ["Modellieren", "Verwalten"], "ohne Ablauf")
    page.locator("#api-key-done").click()
    expect(page.locator(".api-key-item", has_text="Agent")).to_contain_text("Lesen, Modellieren, Verwalten · ohne Ablauf")
    _, identity = gateway(agent)
    assert identity["x-user-admin"] == "false", "dev never signed in with the admin group here"
    # An agent that may model creates a flow, saves it, checks and deploys it.
    identity["x-user-roles"] = "everyone,antragsteller"
    failed, flow = mcp(identity, "create_flow", {"name": "Per Agent", "owner_role": "antragsteller"})
    assert not failed, flow
    bpmn = open(os.path.join(HERE, "leave.bpmn")).read()
    failed, check = mcp(identity, "check_bpmn", {"bpmn": bpmn})
    assert not failed and [problem["code"] for problem in check["problems"]] == ["unknown_element"], check
    failed, element = mcp(identity, "create_element", {"key": "antrag-stellen", "name": "Antrag stellen"})
    assert not failed, element
    failed, check = mcp(identity, "check_bpmn", {"bpmn": bpmn})
    assert not failed and check["valid"], check
    failed, saved = mcp(identity, "save_draft", {"flow": "Per Agent", "bpmn": bpmn})
    assert not failed, saved
    failed, version = mcp(identity, "deploy_flow", {"flow": flow["key"]})
    assert not failed and version["number"] == 1, version
    failed, read = mcp(identity, "get_flow", {"flow": flow["id"]})
    assert not failed and read["newestVersion"]["number"] == 1 and "<bpmn:definitions" in read["newestVersion"]["bpmn"], read
    failed, text = mcp(identity, "start_instance", {"flow": flow["key"]})
    assert failed and text.startswith("403 scope_missing"), "starting is work, not modelling: " + text
    page.close()

    # Bob has no admin rights: no scope "Verwalten", no list of everyone.
    preview("bob", "false")
    page = context.new_page()
    page.on("pageerror", lambda error: errors.append(str(error)))
    open_keys(page)
    expect(page.locator("#api-key-scopes label", has_text="Verwalten")).to_have_count(0)
    expect(page.locator("#api-keys-all-row")).to_be_hidden()
    expect(page.locator(".api-key-item")).to_have_count(0)
    bobs = create(page, "Bobs Skript", [], "1 Jahr")
    page.locator("#api-key-done").click()
    page.close()

    # The admin sees everyone's keys and revokes Bob's.
    preview("dev", "true")
    page = context.new_page()
    page.on("pageerror", lambda error: errors.append(str(error)))
    open_keys(page)
    expect(page.locator(".api-key-item")).to_have_count(2)
    page.locator("#api-keys-all").check()
    bob_item = page.locator(".api-key-item", has_text="Bobs Skript")
    expect(bob_item).to_contain_text("von bob")
    expect(bob_item.get_by_role("button", name="Umbenennen: Bobs Skript")).to_have_count(0)
    page.once("dialog", lambda dialog: dialog.accept())
    bob_item.get_by_role("button", name="Widerrufen: Bobs Skript").click()
    expect(page.locator("#api-keys-notice")).to_have_text("API-Schlüssel „Bobs Skript“ ist widerrufen.")
    expect(page.locator(".api-key-item", has_text="Bobs Skript")).to_have_count(0)
    assert gateway(bobs)[0] == 401
    assert gateway(secret)[0] == 204
    page.close()

    # Phone, dark: the new key in its box.
    for scheme in ["light", "dark"]:
        phone = browser.new_page(viewport={"width": 390, "height": 844}, is_mobile=True, color_scheme=scheme)
        phone.on("pageerror", lambda error: errors.append(str(error)))
        open_keys(phone)
        create(phone, f"Handy {scheme}", ["Arbeiten"], "90 Tage")
        width = phone.evaluate("document.documentElement.scrollWidth")
        assert width <= 390, f"page scrolls sideways: {width}"
        phone.screenshot(path=f"{HERE}/52-api-keys-phone-{scheme}.png", full_page=True)
        phone.close()
    browser.close()

assert not errors, errors
print("api keys flow ok")
