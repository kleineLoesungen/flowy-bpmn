import { type ApiKey, type KeyScope, keys } from '../../api/keys';
import { create, formatDateTime } from '../../dom';
import { messages } from '../../messages';
import { type ExpiryChoice, hasExpired, lastDay, today } from './expiry';

/** Elements of the API keys page in index.html. */
export interface ApiKeysUi {
  form: HTMLFormElement;
  name: HTMLInputElement;
  /** Checkboxes with `value` = scope; `read` is checked and fixed. */
  scopes: HTMLElement;
  expiry: HTMLSelectElement;
  expiryDay: HTMLInputElement;
  /** Shows a new key once. */
  secretBox: HTMLElement;
  secret: HTMLElement;
  /** Where agents connect over MCP. */
  mcp: HTMLElement;
  copy: HTMLButtonElement;
  done: HTMLButtonElement;
  /** Admins only: show everyone's keys. */
  all: HTMLInputElement;
  allRow: HTMLElement;
  list: HTMLElement;
  notice: HTMLElement;
}

const SCOPES: KeyScope[] = ['read', 'work', 'model', 'admin'];
const EXPIRY_CHOICES: ExpiryChoice[] = ['30', '90', '365', 'never', 'day'];

/**
 * API keys (ADR 24): everyone creates keys for scripts and AI agents with the
 * rights they need, sees a new key exactly once, renames and revokes their
 * keys. Admins may also see and revoke everyone's.
 */
export class ApiKeysPage {
  private keys: ApiKey[] = [];

  constructor(
    private readonly me: { userId: string; isAdmin: boolean },
    private readonly ui: ApiKeysUi,
    private readonly describeError: (error: unknown) => string,
  ) {
    this.buildForm();
    ui.allRow.hidden = !me.isAdmin;
    ui.all.addEventListener('change', () => void this.run(() => this.load()));
    ui.copy.addEventListener('click', () => {
      void navigator.clipboard.writeText(ui.secret.textContent ?? '').then(
        () => {
          ui.copy.textContent = messages.copied;
        },
        () => {
          // Without clipboard access the person selects the key by hand.
          window.getSelection()?.selectAllChildren(ui.secret);
        },
      );
    });
    ui.done.addEventListener('click', () => this.hideSecret());
    ui.form.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.run(async () => {
        const scopes = [...ui.scopes.querySelectorAll<HTMLInputElement>('input:checked')].map(
          (input) => input.value as KeyScope,
        );
        const created = await keys.create({
          name: ui.name.value.trim(),
          scopes,
          expiresOn: lastDay(ui.expiry.value as ExpiryChoice, today(), ui.expiryDay.value),
        });
        ui.form.reset();
        this.resetForm();
        this.showSecret(created.secret);
        await this.load();
        this.notify('success', messages.apiKeyCreated(created.key.name));
      });
    });
  }

  async show(): Promise<void> {
    this.hideSecret();
    await this.run(() => this.load());
  }

  private buildForm(): void {
    const ui = this.ui;
    ui.name.placeholder = messages.apiKeyName;
    ui.name.setAttribute('aria-label', messages.apiKeyName);
    const boxes = SCOPES.filter((scope) => scope !== 'admin' || this.me.isAdmin).map((scope) => {
      const input = create('input');
      input.type = 'checkbox';
      input.value = scope;
      input.checked = scope === 'read';
      input.disabled = scope === 'read';
      return create('label', { className: 'check-row' }, [
        input,
        create('span', { text: messages.scopeNames[scope] }),
        create('span', { className: 'muted', text: messages.scopeHints[scope] }),
      ]);
    });
    ui.scopes.replaceChildren(
      create('legend', { text: messages.apiKeyScopes }),
      ...boxes,
    );
    ui.expiry.replaceChildren(
      ...EXPIRY_CHOICES.map((choice) => {
        const option = create('option', { text: messages.expiryChoices[choice] });
        option.value = choice;
        return option;
      }),
    );
    ui.expiry.addEventListener('change', () => this.resetDay());
    ui.expiryDay.setAttribute('aria-label', messages.apiKeyLastDay);
    this.resetForm();
  }

  /** Back to 90 days and only "read"; a reset form would also clear the fixed box. */
  private resetForm(): void {
    this.ui.expiry.value = '90';
    for (const input of this.ui.scopes.querySelectorAll<HTMLInputElement>('input')) {
      input.checked = input.value === 'read';
    }
    this.resetDay();
  }

  private resetDay(): void {
    const own = this.ui.expiry.value === 'day';
    this.ui.expiryDay.hidden = !own;
    this.ui.expiryDay.required = own;
    this.ui.expiryDay.min = today();
  }

  private showSecret(secret: string): void {
    this.ui.secret.textContent = secret;
    this.ui.mcp.textContent = messages.apiKeyMcp(`${window.location.origin}/mcp`);
    this.ui.copy.textContent = messages.copy;
    this.ui.secretBox.hidden = false;
    this.ui.secretBox.scrollIntoView({ block: 'nearest' });
  }

  private hideSecret(): void {
    this.ui.secret.textContent = '';
    this.ui.secretBox.hidden = true;
  }

  private async load(): Promise<void> {
    this.keys = await keys.list(this.me.isAdmin && this.ui.all.checked);
    this.render();
  }

  private render(): void {
    if (this.keys.length === 0) {
      this.ui.list.replaceChildren(create('li', { className: 'muted', text: messages.noApiKeys }));
      return;
    }
    const on = today();
    this.ui.list.replaceChildren(...this.keys.map((key) => this.item(key, on)));
  }

  private item(key: ApiKey, on: string): HTMLElement {
    const own = key.owner.id === this.me.userId;
    const expired = hasExpired(key.expiresOn, on);
    const actions = own ? [this.renameButton(key), this.revokeButton(key)] : [this.revokeButton(key)];
    const item = create('li', { className: 'element-item api-key-item' }, [
      create('span', { className: 'user-name', text: key.name }),
      create('code', { text: `${key.prefix}…` }),
      create('span', { className: 'muted', text: facts(key, expired, own).join(' · ') }),
      create('span', { className: 'api-key-actions' }, actions),
    ]);
    item.dataset.expired = String(expired);
    return item;
  }

  private renameButton(key: ApiKey): HTMLButtonElement {
    return actionButton(messages.rename, key.name, '', () => {
      const next = window.prompt(messages.apiKeyRenamePrompt, key.name)?.trim();
      if (!next || next === key.name) {
        return;
      }
      void this.run(async () => {
        await keys.rename(key.id, next);
        await this.load();
        this.notify('success', messages.apiKeyRenamed(next));
      });
    });
  }

  private revokeButton(key: ApiKey): HTMLButtonElement {
    return actionButton(messages.apiKeyRevoke, key.name, 'danger-link', () => {
      if (!window.confirm(messages.apiKeyRevokeConfirm(key.name))) {
        return;
      }
      void this.run(async () => {
        await keys.revoke(key.id);
        await this.load();
        this.notify('success', messages.apiKeyRevoked(key.name));
      });
    });
  }

  private notify(kind: 'success' | 'error', text: string): void {
    this.ui.notice.textContent = text;
    this.ui.notice.dataset.kind = kind;
    this.ui.notice.hidden = false;
  }

  private async run(action: () => Promise<void>): Promise<void> {
    this.ui.notice.hidden = true;
    try {
      await action();
    } catch (error) {
      console.error('API key action failed', error);
      this.notify('error', this.describeError(error));
    }
  }
}

/** What the list says about a key: owner (if not one's own), rights, expiry, last use. */
function facts(key: ApiKey, expired: boolean, own: boolean): string[] {
  const facts = [
    key.scopes.map((scope) => messages.scopeNames[scope]).join(', '),
    key.expiresOn === null
      ? messages.apiKeyNoExpiry
      : (expired ? messages.apiKeyExpired : messages.apiKeyValidUntil)(germanDay(key.expiresOn)),
    key.lastUsedAt === null ? messages.apiKeyNeverUsed : messages.apiKeyLastUsed(formatDateTime(key.lastUsedAt)),
  ];
  return own ? facts : [messages.apiKeyOwner(key.owner.name ?? key.owner.id), ...facts];
}

/** A link-like button for a key, named with the key for screen readers. */
function actionButton(text: string, keyName: string, extraClass: string, onClick: () => void): HTMLButtonElement {
  const button = create('button', { className: `link-button ${extraClass}`.trim(), text });
  button.type = 'button';
  button.setAttribute('aria-label', `${text}: ${keyName}`);
  button.addEventListener('click', onClick);
  return button;
}

/** `2027-03-31` → `31.03.2027`. */
function germanDay(day: string): string {
  const [year, month, date] = day.split('-');
  return `${date}.${month}.${year}`;
}
