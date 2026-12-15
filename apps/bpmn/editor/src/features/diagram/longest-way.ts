/**
 * The longest way through a flow in working days (ADR 22), apart from the
 * diagram, so it can be tested on its own: after a choice the longer branch
 * counts, of parallel branches the longest, and a way back is walked once.
 * `apps/bpmn/model` (`durations.rs`) computes the same on the server.
 *
 * @param starts ids where the flow begins
 * @param next ids a node leads to along sequence flows
 * @param days working days a node takes; 0 for nodes without
 * @returns the days of the longest way from any start
 */
export function longestWay(
  starts: readonly string[],
  next: (id: string) => readonly string[],
  days: (id: string) => number,
): number {
  const longest = new Map<string, number>();
  const onPath = new Set<string>();
  const walk = (id: string): number => {
    const known = longest.get(id);
    if (known !== undefined) {
      return known;
    }
    onPath.add(id);
    let after = 0;
    for (const target of next(id)) {
      // A flow back to a node on the way closes a loop: walked once, not again.
      if (!onPath.has(target)) {
        after = Math.max(after, walk(target));
      }
    }
    onPath.delete(id);
    const total = days(id) + after;
    longest.set(id, total);
    return total;
  };
  return Math.max(0, ...starts.map(walk));
}
