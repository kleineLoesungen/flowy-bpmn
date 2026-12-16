/**
 * Links from outside, such as the Notion export (issue #143), carry the flow
 * in the query: `/?flow=<id>` opens it, `/?flow=<id>&start=1` also its start
 * form. Unlike the hash, the query survives the login redirect, which sees
 * only path and query. After loading, flowy turns it into its view.
 */
const ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/** The view for the query of `search`, or `null` if it names no flow. */
export function viewFromQuery(search: string): string | null {
  const params = new URLSearchParams(search);
  const flow = params.get('flow');
  if (flow === null || !ID.test(flow)) {
    return null;
  }
  return params.has('start') ? `processes?id=${flow}&start=1` : `processes?id=${flow}`;
}

/**
 * The role the caller lacks to start a flow, or `null` if they may (or it is
 * not known, as for flows without a version: then the engine decides).
 */
export function missingStartRole(startRole: string | undefined, ownRoles: readonly string[]): string | null {
  if (startRole === undefined || ownRoles.includes(startRole)) {
    return null;
  }
  return startRole;
}
