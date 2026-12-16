import type { Average, RunTimes } from '../../api/store';
import { messages } from '../../messages';

/**
 * How long a flow and its tasks really take (issues #145 and #152), in words
 * beside the planned durations of ADR 22. Nothing while no case or pass is done.
 */
export function flowAverageText(runTimes: RunTimes | undefined): string | undefined {
  const average = runTimes?.instances;
  return average && messages.flowAverage(averageTime(average), average.count);
}

/** An average below a working day in hours, else in working days. */
export function averageTime(average: Average): string {
  return average.days < 1 ? messages.hours(average.hours) : messages.averageDays(average.days);
}

/** The average of one task or call task, by element id. */
export function taskAverage(runTimes: RunTimes | undefined, taskId: string): Average | undefined {
  return runTimes?.tasks[taskId];
}

/** A task's average as a line of its own, under its planned duration. */
export function taskAverageLine(runTimes: RunTimes | undefined, taskId: string): string | undefined {
  const average = taskAverage(runTimes, taskId);
  return average && messages.taskAverageLine(averageTime(average), average.count);
}
