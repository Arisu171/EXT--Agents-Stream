import { applyPatch, structuredPatch } from 'diff';
import { detectEol, fromLf, toLf } from './eol';
import { SnapshotState } from './snapshotStore';

const MAX_ACTIONS = 100;

/**
 * Summary: One reversible review step on one file.
 * Notice:
 * - `snapshot` is the before-image as it was before the step.
 * - `write` is present only when the step changed the file on disk. Its `after` is undefined when the step
 *   deleted the file.
 * - `resolved` marks the step that removed the file from the pending list.
 * - Steps of one bulk action share the same `action` number.
 */
export interface ReviewStep {
  action: number;
  kind: 'block' | 'file';
  absPath: string;
  displayPath: string;
  resolved: boolean;
  snapshot: SnapshotState;
  write?: { before: string; after: string | undefined };
}

/**
 * Summary: In-memory undo stack for accept and reject.
 * Notice:
 * - It lives as long as the window and keeps the last 100 actions, like the undo stack of a file manager.
 * - Steps of one file are only ever undone newest first, so a step always finds the state it left behind.
 */
export class ReviewHistory {
  private steps: ReviewStep[] = [];
  private lastAction = 0;

  /** Summary: Starts a new action, dropping the oldest one when the stack is full. */
  beginAction(): number {
    const actions = new Set(this.steps.map((step) => step.action));
    if (actions.size >= MAX_ACTIONS) {
      const oldest = this.steps[0]!.action;
      this.steps = this.steps.filter((step) => step.action !== oldest);
    }
    this.lastAction += 1;
    return this.lastAction;
  }

  push(step: ReviewStep): void {
    this.steps.push(step);
  }

  /**
   * Summary: Finds the block step that an undo started from this file reverses.
   * Output: The newest relevant step when it is a block, else the newest step of this file when that is one.
   */
  peekBlock(absPath: string | undefined): ReviewStep | undefined {
    const newest = this.newestRelevant(absPath);
    if (newest?.kind === 'block') { return newest; }
    const own = this.top(absPath);
    return own?.kind === 'block' ? own : undefined;
  }

  /**
   * Summary: Finds the steps that a whole-file undo started from this file reverses, newest first.
   * Output: Every file of a bulk action, or every block step since the file last became pending.
   */
  peekFile(absPath: string | undefined): ReviewStep[] {
    const newest = this.newestRelevant(absPath);
    if (!newest) { return []; }
    if (newest.kind === 'file') {
      return this.steps
        .filter((step) => step.action === newest.action && this.top(step.absPath) === step)
        .reverse();
    }
    const own = this.steps.filter((step) => step.absPath === newest.absPath).reverse();
    const end = own.findIndex((step, i) => i > 0 && (step.resolved || step.kind === 'file'));
    return end === -1 ? own : own.slice(0, end);
  }

  remove(steps: readonly ReviewStep[]): void {
    const gone = new Set(steps);
    this.steps = this.steps.filter((step) => !gone.has(step));
  }

  dropWhere(matches: (absPath: string) => boolean): void {
    this.steps = this.steps.filter((step) => !matches(step.absPath));
  }

  private top(absPath: string | undefined): ReviewStep | undefined {
    for (let i = this.steps.length - 1; i >= 0; i--) {
      if (this.steps[i]!.absPath === absPath) { return this.steps[i]; }
    }
    return undefined;
  }

  /** Notice: Considers this file and files that left the pending list, never other files still under review. */
  private newestRelevant(absPath: string | undefined): ReviewStep | undefined {
    const seen = new Set<string>();
    for (let i = this.steps.length - 1; i >= 0; i--) {
      const step = this.steps[i]!;
      const isTop = !seen.has(step.absPath);
      seen.add(step.absPath);
      if (isTop && (step.resolved || step.absPath === absPath)) { return step; }
    }
    return undefined;
  }
}

/**
 * Summary: Reverses a content change while keeping edits made after it.
 * Input: `current` is the text now; `before` and `after` are the texts around the change being reversed.
 * Output: The restored text, or undefined when later edits touch the same lines.
 */
export function reverseChange(current: string, before: string, after: string): string | undefined {
  const currentLf = toLf(current);
  const beforeLf = toLf(before);
  const afterLf = toLf(after);
  if (currentLf === afterLf) { return before; }
  if (currentLf === beforeLf) { return current; }
  const merged = applyPatch(currentLf, structuredPatch('', '', afterLf, beforeLf));
  return merged === false ? undefined : fromLf(merged, detectEol(current));
}
