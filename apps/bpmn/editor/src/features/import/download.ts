/**
 * Downloads flows as .bpmn files (issue #94): the draft as it is shown,
 * unsaved changes included, or a version; for admins all flows as one ZIP
 * archive (issue #159).
 */

/** `<key>.bpmn` for the draft, `<key>-v<n>.bpmn` for a version. */
export function bpmnFileName(key: string, version?: number): string {
  const name = key.trim() || 'flow';
  return version === undefined ? `${name}.bpmn` : `${name}-v${String(version)}.bpmn`;
}

/** The archive of all flows, named after the day it was made. */
export function allFlowsFileName(day: Date): string {
  const pad = (value: number) => String(value).padStart(2, '0');
  return `flowy-flows-${String(day.getFullYear())}-${pad(day.getMonth() + 1)}-${pad(day.getDate())}.zip`;
}

/** Hands `xml` to the browser as a file to save. */
export function saveBpmnFile(fileName: string, xml: string): void {
  saveFile(fileName, new Blob([xml], { type: 'application/xml' }));
}

/** Hands a ZIP archive to the browser as a file to save. */
export function saveZipFile(fileName: string, zip: Uint8Array): void {
  saveFile(fileName, new Blob([zip as BlobPart], { type: 'application/zip' }));
}

function saveFile(fileName: string, blob: Blob): void {
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = fileName;
  link.hidden = true;
  document.body.append(link);
  link.click();
  link.remove();
  // The browser has taken the file once the click is handled.
  setTimeout(() => URL.revokeObjectURL(url), 0);
}
