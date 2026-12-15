// Keys of catalog entries and roles, made from what people type; kept apart
// from the pages, so they are tested without a browser.

/**
 * Turns a role name into a key: lowercase letters, digits and hyphens,
 * e.g. "Teamleitung Süd" → "teamleitung-sued".
 */
export function keyFromName(name: string): string {
  return name
    .toLowerCase()
    .replaceAll('ä', 'ae')
    .replaceAll('ö', 'oe')
    .replaceAll('ü', 'ue')
    .replaceAll('ß', 'ss')
    .normalize('NFKD')
    // Accents split off by NFKD are dropped, so "Crème" becomes "creme", not "cre-me".
    .replace(/\p{M}/gu, '')
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 63);
}
