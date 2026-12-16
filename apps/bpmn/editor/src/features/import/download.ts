/**
 * Downloads a flow as a .bpmn file (issue #94): the draft as it is shown,
 * unsaved changes included, or a version.
 */

/** `<key>.bpmn` for the draft, `<key>-v<n>.bpmn` for a version. */
export function bpmnFileName(key: string, version?: number): string {
  const name = key.trim() || 'flow';
  return version === undefined ? `${name}.bpmn` : `${name}-v${String(version)}.bpmn`;
}

/** Hands `xml` to the browser as a file to save. */
export function saveBpmnFile(fileName: string, xml: string): void {
  const url = URL.createObjectURL(new Blob([xml], { type: 'application/xml' }));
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
