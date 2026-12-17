import { type ExportTarget, exporter, type MissingDiagram } from '../../api/exporter';
import { store } from '../../api/store';
import { create, formatDateTime } from '../../dom';
import { currentLanguage, LANGUAGES, type Language, messages } from '../../messages';
import { drawing } from '../diagram/drawing';
import { databaseTitle, failures, looksLikeNotionPage, statusParts } from './status';

/** Elements of the exports page in index.html. */
export interface ExportsUi {
  form: HTMLFormElement;
  name: HTMLInputElement;
  credential: HTMLSelectElement;
  page: HTMLInputElement;
  language: HTMLSelectElement;
  database: HTMLInputElement;
  noCredential: HTMLElement;
  list: HTMLElement;
  missing: HTMLElement;
  missingText: HTMLElement;
  draw: HTMLButtonElement;
  notice: HTMLElement;
}

/**
 * Exports of flows as documentation (ADR 25), for admins: where to, how it
 * stands, "Alles neu", pause and remove; and drawing the diagrams versions
 * still lack, since only the browser can draw them.
 */
export class ExportsPage {
  private credentialNames = new Map<string, string>();
  private missing: MissingDiagram[] = [];

  constructor(
    private readonly ui: ExportsUi,
    private readonly describeError: (error: unknown) => string,
  ) {
    ui.language.replaceChildren(...LANGUAGES.map((language) => languageOption(language)));
    ui.page.addEventListener('input', () => ui.page.setCustomValidity(''));
    ui.form.addEventListener('submit', (event) => {
      event.preventDefault();
      if (!looksLikeNotionPage(ui.page.value)) {
        ui.page.setCustomValidity(messages.exportPageInvalid);
        ui.page.reportValidity();
        return;
      }
      void this.run(async () => {
        const created = await exporter.create(ui.name.value.trim(), {
          credentialKey: ui.credential.value,
          parentPage: ui.page.value.trim(),
          language: ui.language.value as Language,
          databaseName: ui.database.value.trim() || undefined,
        });
        ui.form.reset();
        await this.load();
        this.notify('success', messages.exportCreated(created.name));
      });
    });
    ui.draw.addEventListener('click', () => void this.run(() => this.drawMissing()));
  }

  async show(): Promise<void> {
    await this.run(() => this.load());
  }

  private async load(): Promise<void> {
    const [targets, credentials, missing] = await Promise.all([
      exporter.list(),
      store.listCredentials(),
      exporter.missingDiagrams(),
    ]);
    this.credentialNames = new Map(credentials.map((credential) => [credential.key, credential.name]));
    this.renderCredentials();
    this.missing = missing;
    this.renderMissing();
    this.ui.list.replaceChildren(
      ...(targets.length === 0
        ? [create('li', { className: 'muted', text: messages.noExports })]
        : targets.map((target) => this.item(target))),
    );
  }

  private renderCredentials(): void {
    const pick = create('option', { text: messages.exportCredentialPick });
    pick.value = '';
    const options = [...this.credentialNames].map(([key, name]) => {
      const option = create('option', { text: name });
      option.value = key;
      return option;
    });
    this.ui.credential.replaceChildren(pick, ...options);
    this.ui.noCredential.hidden = options.length > 0;
  }

  private renderMissing(): void {
    this.ui.missing.hidden = this.missing.length === 0;
    this.ui.missingText.textContent = messages.missingDiagramsHint(this.missing.length);
    this.ui.draw.textContent = messages.drawDiagrams(this.missing.length);
    this.ui.draw.disabled = false;
  }

  private item(target: ExportTarget): HTMLElement {
    const credential = this.credentialNames.get(target.settings.credentialKey) ?? target.settings.credentialKey;
    const body = create('div', { className: 'export-body' }, [
      create('span', { className: 'user-name', text: target.name }),
      create('span', {
        className: 'muted',
        text: messages.exportTo(
          databaseTitle(target.settings),
          credential,
          messages.languageNames[target.settings.language ?? 'de'],
        ),
      }),
      create('span', { className: 'export-status', text: statusParts(target, formatDateTime).join(' · ') }),
    ]);
    if (target.lastError !== null) {
      body.append(create('p', { className: 'export-error', text: `${messages.exportStuck} ${target.lastError}` }));
    }
    const failed = create('ul', { className: 'plain-list export-failures' });
    failed.hidden = true;
    body.append(failed);
    const actions = [
      this.action(messages.exportRefresh, async () => {
        await exporter.refresh(target.id);
        return messages.exportRefreshStarted(target.name);
      }),
      this.action(target.enabled ? messages.exportPause : messages.exportResume, async () => {
        await exporter.update(target.id, { enabled: !target.enabled });
        return target.enabled ? messages.exportPausedNotice(target.name) : messages.exportResumed(target.name);
      }),
      this.renameDatabaseButton(target),
      this.removeButton(target),
    ];
    if (target.failed > 0) {
      actions.unshift(this.failuresButton(target, failed));
    }
    return create('li', { className: 'element-item export-item' }, [
      body,
      create('div', { className: 'export-actions' }, actions),
    ]);
  }

  /** A button that runs `act`, reloads and shows what `act` returns. */
  private action(label: string, act: () => Promise<string>): HTMLButtonElement {
    const button = create('button', { className: 'link-button', text: label });
    button.type = 'button';
    button.addEventListener('click', () => {
      void this.run(async () => {
        const done = await act();
        await this.load();
        this.notify('success', done);
      });
    });
    return button;
  }

  /** Renames the database in Notion; it keeps its pages (issue #156). */
  private renameDatabaseButton(target: ExportTarget): HTMLButtonElement {
    const button = create('button', { className: 'link-button', text: messages.exportRenameDatabase });
    button.type = 'button';
    button.addEventListener('click', () => {
      const next = window.prompt(messages.exportRenameDatabasePrompt, databaseTitle(target.settings));
      if (next === null) {
        return;
      }
      const settings = { ...target.settings, databaseName: next.trim() || undefined };
      void this.run(async () => {
        await exporter.update(target.id, { settings });
        await this.load();
        this.notify('success', messages.exportDatabaseRenamed(databaseTitle(settings)));
      });
    });
    return button;
  }

  private removeButton(target: ExportTarget): HTMLButtonElement {
    const button = create('button', { className: 'link-button danger-link', text: messages.exportRemove });
    button.type = 'button';
    button.setAttribute('aria-label', messages.deleteEntryOf(target.name));
    button.addEventListener('click', () => {
      if (!window.confirm(messages.exportRemoveConfirm(target.name))) {
        return;
      }
      void this.run(async () => {
        await exporter.remove(target.id);
        await this.load();
        this.notify('success', messages.exportRemoved(target.name));
      });
    });
    return button;
  }

  private failuresButton(target: ExportTarget, list: HTMLElement): HTMLButtonElement {
    const button = create('button', { className: 'link-button', text: messages.exportShowFailures });
    button.type = 'button';
    button.addEventListener('click', () => {
      void this.run(async () => {
        const [flows, processes] = await Promise.all([exporter.flows(target.id), store.listProcesses()]);
        const names = new Map(processes.map((process) => [process.id, process.name]));
        list.replaceChildren(
          ...failures(flows, names).map((failure) =>
            create('li', {}, [create('strong', { text: failure.name }), create('span', { text: ` ${failure.error}` })]),
          ),
        );
        list.hidden = false;
        button.hidden = true;
      });
    });
    return button;
  }

  /** Draws each missing diagram from its version and saves it in the Store. */
  private async drawMissing(): Promise<void> {
    const total = this.missing.length;
    const failed: string[] = [];
    this.ui.draw.disabled = true;
    for (const [index, flow] of this.missing.entries()) {
      this.ui.draw.textContent = messages.drawingDiagrams(index + 1, total);
      try {
        const version = await store.getVersion(flow.processId, flow.version);
        await store.saveDiagram(flow.processId, flow.version, await drawing(version.xml));
      } catch (error) {
        console.warn('Drawing a missing diagram failed', flow.processId, error);
        failed.push(flow.name);
      }
    }
    await this.load();
    const drawn = messages.diagramsDrawn(total - failed.length);
    if (failed.length === 0) {
      this.notify('success', drawn);
    } else {
      this.notify('error', `${drawn} ${messages.diagramsNotDrawn(failed.join(', '))}`);
    }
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
      console.error('Export action failed', error);
      this.notify('error', this.describeError(error));
    }
  }
}

/** A language to export in, named in its own words; the one flowy is shown in comes first chosen. */
function languageOption(language: Language): HTMLOptionElement {
  const option = create('option', { text: messages.languageNames[language] });
  option.value = language;
  option.defaultSelected = language === currentLanguage();
  return option;
}
