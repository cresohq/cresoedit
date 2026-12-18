// Running issues of a Pilot overview. Kept free of DOM and other imports so it can be tested
// with `node --test`.

/** Every running issue; desktops from before parallel runs only send `current`. */
export function pilotRuns(pilot) {
  if (Array.isArray(pilot?.runs) && pilot.runs.length > 0) return pilot.runs;
  return pilot?.current ? [pilot.current] : [];
}

/** Chips of one run card: step, slot (only while several issues run), provider. */
export function runChips(run, runCount) {
  const chips = [run.phase];
  if (runCount > 1 && run.slot) chips.push(`Slot ${run.slot}`);
  if (run.provider) chips.push(run.provider);
  return chips;
}

/** The `pilot_control` action that stops one running issue. */
export function stopIssueAction(number) {
  return { stop_issue: { issue: number } };
}
