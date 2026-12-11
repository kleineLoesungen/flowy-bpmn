import type { Problem } from '../../api/store';
import { create } from '../../dom';
import { messages } from '../../messages';

/** Text for a problem: the German text for its code, else the Store's message. */
export function describeProblem(problem: Problem): string {
  return messages.problems[problem.code] ?? problem.message;
}

/**
 * The list of problems below the diagram. Clicking a problem that belongs to an
 * element calls `onSelect` with the element id.
 */
export class ProblemPanel {
  constructor(
    private readonly panel: HTMLElement,
    private readonly title: HTMLElement,
    private readonly list: HTMLElement,
    private readonly onSelect: (elementId: string) => void,
  ) {}

  /** `title` replaces the count, e.g. for hints that do not block (issue #66). */
  show(problems: Problem[], nameOf: (elementId: string) => string | undefined, title?: string): void {
    this.title.textContent = title ?? messages.problemsTitle(problems.length);
    this.list.replaceChildren(...problems.map((problem) => this.item(problem, nameOf)));
    this.panel.hidden = problems.length === 0;
  }

  hide(): void {
    this.panel.hidden = true;
    this.list.replaceChildren();
  }

  private item(problem: Problem, nameOf: (elementId: string) => string | undefined): HTMLElement {
    const text = create('span', { text: describeProblem(problem) });
    const { elementId } = problem;
    if (elementId === undefined) {
      return create('li', {}, [text]);
    }
    const label = create('strong', { text: nameOf(elementId) ?? elementId });
    const button = create('button', { className: 'problem-link' }, [label, text]);
    button.type = 'button';
    button.addEventListener('click', () => this.onSelect(elementId));
    return create('li', {}, [button]);
  }
}
