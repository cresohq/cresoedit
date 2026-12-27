// The routine form without its fields on screen: the values it starts with, what the schedule
// choices do, and what is sent. The rules are those of the desktop form
// (`creso-ui-pilot/src/routines/form_fields.rs`); the computer checks everything again.

/** The repeat choices in order. */
export const QUICK_CHOICES = ["daily", "weekdays", "weekly", "monthly", "custom"];
export const UNITS = ["days", "weeks", "months", "years"];
export const WEEKDAYS = [
  { id: "mon", short: "Mon", name: "Monday" },
  { id: "tue", short: "Tue", name: "Tuesday" },
  { id: "wed", short: "Wed", name: "Wednesday" },
  { id: "thu", short: "Thu", name: "Thursday" },
  { id: "fri", short: "Fri", name: "Friday" },
  { id: "sat", short: "Sat", name: "Saturday" },
  { id: "sun", short: "Sun", name: "Sunday" },
];
const WORKDAYS = ["mon", "tue", "wed", "thu", "fri"];
const MAX_EVERY = 999;

/** `YYYY-MM-DD` as year, month, and day, or `null` when there is no such date. */
export function parseDate(text) {
  const match = /^(\d{4})-(\d{1,2})-(\d{1,2})$/.exec(String(text ?? "").trim());
  if (!match) return null;
  const [year, month, day] = match.slice(1).map(Number);
  const date = new Date(Date.UTC(year, month - 1, day));
  if (date.getUTCMonth() !== month - 1 || date.getUTCDate() !== day) return null;
  return { year, month, day };
}

/** The weekday (`mon`…) of a `YYYY-MM-DD` date. */
export function weekdayOf(text) {
  const { year, month, day } = parseDate(text) || { year: 1970, month: 1, day: 1 };
  return WEEKDAYS[(new Date(Date.UTC(year, month - 1, day)).getUTCDay() + 6) % 7].id;
}

/** `1st`, `2nd`, `3rd`, `4th`, `11th`, `21st`, … */
export function ordinal(day) {
  const teen = day % 100 >= 11 && day % 100 <= 13;
  return `${day}${(!teen && { 1: "st", 2: "nd", 3: "rd" }[day % 10]) || "th"}`;
}

/** The schedule of a repeat choice that starts `today`. */
export function quickSchedule(choice, today, time) {
  const schedule = { repeat: choice, every: 1, unit: "days", time, start: today, ends: "never" };
  if (choice === "weekdays") return { ...schedule, unit: "weeks", weekdays: [...WORKDAYS] };
  if (choice === "weekly") return { ...schedule, unit: "weeks", weekdays: [weekdayOf(today)] };
  if (choice === "monthly") return { ...schedule, unit: "months", month_day: parseDate(today)?.day ?? 1 };
  return schedule;
}

/** What the fields under Custom… show for `schedule`. */
function customValues(schedule) {
  const { ends } = schedule;
  return {
    every: String(schedule.every ?? 1),
    unit: schedule.unit,
    weekdays: schedule.weekdays?.length ? [...schedule.weekdays] : [weekdayOf(schedule.start)],
    monthDay: String(schedule.month_day ?? parseDate(schedule.start)?.day ?? 1),
    start: schedule.start,
    ends: ends?.on ? "on" : ends?.after_runs ? "after" : "never",
    endDate: ends?.on || schedule.start,
    endRuns: String(ends?.after_runs ?? 10),
  };
}

/** The form's values from what the computer sent (`RoutineFormDto`). */
export function formValues(dto) {
  return {
    name: dto.name,
    prompt: dto.prompt,
    quick: dto.schedule.repeat,
    quickSchedule: dto.schedule,
    time: dto.schedule.time,
    ...customValues(dto.schedule),
    provider: dto.provider,
    profileId: dto.profile_id ?? null,
    model: dto.model ?? null,
    thinking: dto.thinking ?? null,
    folder: dto.folder,
    catchUp: dto.catch_up,
    today: dto.today,
  };
}

/**
 * Picks a repeat choice. A quick choice starts today; Custom… starts from the schedule shown so
 * far.
 */
export function pickQuick(values, choice) {
  if (choice === values.quick) return values;
  if (choice === "custom") {
    return { ...values, quick: choice, ...customValues(values.quickSchedule) };
  }
  const schedule = quickSchedule(choice, values.today, values.time);
  return { ...values, quick: choice, quickSchedule: schedule };
}

/**
 * Label of a repeat choice. Weekly and monthly name the day of the current schedule when it is
 * that choice, else today's.
 */
export function quickLabel(values, choice) {
  const own = values.quickSchedule.repeat === choice ? values.quickSchedule : null;
  switch (choice) {
    case "daily":
      return "Daily";
    case "weekdays":
      return "Every weekday";
    case "weekly": {
      const id = own?.weekdays?.[0] ?? weekdayOf(values.today);
      return `Weekly on ${WEEKDAYS.find((day) => day.id === id)?.name ?? id}`;
    }
    case "monthly":
      return `Monthly on the ${ordinal(own?.month_day ?? parseDate(values.today)?.day ?? 1)}`;
    default:
      return "Custom…";
  }
}

/** Picks an agent; account, model, and thinking level go back to its defaults. */
export function pickProvider(values, provider) {
  if (provider === values.provider) return values;
  return { ...values, provider, profileId: null, model: null, thinking: null };
}

export function toggleWeekday(values, id) {
  const chosen = new Set(values.weekdays);
  if (!chosen.delete(id)) chosen.add(id);
  return { ...values, weekdays: WEEKDAYS.map((day) => day.id).filter((day) => chosen.has(day)) };
}

function wholeNumber(text) {
  const trimmed = String(text).trim();
  return /^\d{1,9}$/.test(trimmed) ? Number(trimmed) : null;
}

/** `{ schedule }` as the computer reads it, or `{ error }`. */
export function buildSchedule(values) {
  const clock = /^(\d{1,2}):(\d{2})/.exec(values.time || "");
  if (!clock || Number(clock[1]) > 23 || Number(clock[2]) > 59) return { error: "Enter the time." };
  const time = `${clock[1].padStart(2, "0")}:${clock[2]}`;
  if (values.quick !== "custom") return { schedule: { ...values.quickSchedule, time } };

  const every = wholeNumber(values.every);
  if (every === null || every < 1 || every > MAX_EVERY) {
    return { error: `Repeat every 1 to ${MAX_EVERY} ${values.unit}.` };
  }
  if (!parseDate(values.start)) return { error: "Enter the start date." };
  const schedule = { repeat: "custom", every, unit: values.unit, time, start: values.start, ends: "never" };
  // Without a weekday, the routine runs on the start date's one, like on the desktop.
  if (values.unit === "weeks" && values.weekdays.length > 0) schedule.weekdays = values.weekdays;
  if (values.unit === "months") {
    const day = wholeNumber(values.monthDay);
    if (day === null || day < 1 || day > 31) return { error: "Pick a day of the month from 1 to 31." };
    schedule.month_day = day;
  }
  if (values.ends === "on") {
    if (!parseDate(values.endDate)) return { error: "Enter the end date." };
    if (values.endDate < values.start) return { error: "The end date is before the start." };
    schedule.ends = { on: values.endDate };
  } else if (values.ends === "after") {
    const runs = wholeNumber(values.endRuns);
    if (runs === null || runs < 1) return { error: "End after at least one run." };
    schedule.ends = { after_runs: runs };
  }
  return { schedule };
}

/** `{ fields }` to send, or `{ error }`. */
export function routineFields(values) {
  const name = values.name.trim();
  if (!name) return { error: "Give the routine a name." };
  const prompt = values.prompt.trim();
  if (!prompt) return { error: "Write the prompt the agent runs." };
  const { schedule, error } = buildSchedule(values);
  if (error) return { error };
  return {
    fields: {
      name,
      prompt,
      schedule,
      provider: values.provider,
      profile_id: values.profileId,
      model: values.model,
      thinking: values.thinking,
      folder: values.folder,
      catch_up: values.catchUp,
    },
  };
}

/** Whether something was typed or picked since `start`. */
export function isChanged(start, values) {
  return JSON.stringify(start) !== JSON.stringify(values);
}

/** `UTC+2`, `UTC-3:30`, or `UTC`. */
function offsetName(secs) {
  const minutes = Math.abs(Math.round(secs / 60));
  if (minutes === 0) return "UTC";
  const rest = minutes % 60 ? `:${String(minutes % 60).padStart(2, "0")}` : "";
  return `UTC${secs < 0 ? "-" : "+"}${Math.floor(minutes / 60)}${rest}`;
}

/** Whether the clocks in both time zones show the same, now and in other seasons. */
function sameClock(zone, other, now = Date.now()) {
  const clock = (timeZone) => {
    const format = new Intl.DateTimeFormat("en", { timeZone, dateStyle: "short", timeStyle: "short" });
    return [0, 91, 182, 273].map((days) => format.format(now + days * 86_400_000)).join();
  };
  try {
    return zone === other || clock(zone) === clock(other);
  } catch {
    return false; // A zone this browser does not know.
  }
}

/**
 * Name of the computer's time zone when its clock shows another time than the phone's, else
 * `null`. `offsetSecs` is compared when the computer does not know the name of its zone.
 */
export function otherTimeZone(
  computerZone,
  offsetSecs = null,
  phoneZone = Intl.DateTimeFormat().resolvedOptions().timeZone,
  phoneOffsetSecs = -new Date().getTimezoneOffset() * 60,
) {
  if (computerZone) return sameClock(computerZone, phoneZone) ? null : computerZone;
  if (offsetSecs == null || offsetSecs === phoneOffsetSecs) return null;
  return offsetName(offsetSecs);
}
