export const ANDROID = `cQx1_-abcdEF:APA91b${'x'.repeat(134)}`;
export const IPHONE = 'ab'.repeat(32);

export function message(changes = {}) {
  return { to: 'android', address: ANDROID, tag: 'T'.repeat(22), message: 'A'.repeat(379), ...changes };
}
