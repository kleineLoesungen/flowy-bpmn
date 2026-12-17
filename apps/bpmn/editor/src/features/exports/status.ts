import type { ExportTarget, FlowExport, NotionSettings } from '../../api/exporter';
import { locale, messages } from '../../messages';

/** How an export target stands, in short parts for one line. */
export function statusParts(target: ExportTarget, formatTime: (at: string) => string): string[] {
  const parts: string[] = [];
  if (!target.enabled) {
    parts.push(messages.exportPaused);
  } else if (target.refresh) {
    parts.push(messages.exportRefreshing);
  } else if (target.lastRunAt === null) {
    parts.push(messages.exportFirstRun);
  } else {
    parts.push(messages.exportLastRun(formatTime(target.lastRunAt)));
  }
  parts.push(messages.exportedFlows(target.exported));
  if (target.failed > 0) {
    parts.push(messages.exportFailedFlows(target.failed));
  }
  return parts;
}

/** The title of the target's database in Notion: its own name or flowy's in its language (issue #156). */
export function databaseTitle(settings: NotionSettings): string {
  if (settings.databaseName) {
    return settings.databaseName;
  }
  return settings.language === 'en' ? 'flowy – Flows' : 'flowy – Abläufe';
}

/** Flows whose last export failed, by name; a flow no longer known keeps its id. */
export function failures(flows: FlowExport[], names: ReadonlyMap<string, string>): { name: string; error: string }[] {
  return flows
    .filter((flow): flow is FlowExport & { error: string } => flow.error !== null)
    .map((flow) => ({ name: names.get(flow.processId) ?? flow.processId, error: flow.error }))
    .sort((a, b) => a.name.localeCompare(b.name, locale()));
}

/**
 * What an admin may type for the Notion page: a link to it or its id, with the
 * 32 hex digits of the id at the end. Mirrors the exporter's check, to answer
 * before sending.
 */
export function looksLikeNotionPage(text: string): boolean {
  const path = text.trim().split(/[?#]/)[0]?.replace(/\/+$/, '') ?? '';
  const segment = path.split('/').pop() ?? '';
  return (segment.match(/[0-9a-f]/gi) ?? []).length >= 32;
}
