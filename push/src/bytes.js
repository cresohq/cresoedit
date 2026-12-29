const text = new TextEncoder();

export function base64url(bytes) {
  return btoa(String.fromCharCode(...new Uint8Array(bytes)))
    .replaceAll('+', '-')
    .replaceAll('/', '_')
    .replaceAll('=', '');
}

export function fromBase64(encoded) {
  const standard = encoded.replaceAll('-', '+').replaceAll('_', '/');
  return Uint8Array.from(atob(standard), (char) => char.charCodeAt(0));
}

export async function sha256(value) {
  return base64url(await crypto.subtle.digest('SHA-256', text.encode(value)));
}

const ES256 = { name: 'ECDSA', namedCurve: 'P-256', hash: 'SHA-256' };

/** Reads a private key: a JWK, or the bytes of a PKCS #8 file. */
export function signingKey(key) {
  const format = key instanceof Uint8Array ? 'pkcs8' : 'jwk';
  return crypto.subtle.importKey(format, key, ES256, false, ['sign']);
}

/** A signed JSON Web Token. */
export async function signedToken(key, header, claims) {
  const part = (value) => base64url(text.encode(JSON.stringify(value)));
  const content = `${part({ ...header, alg: 'ES256' })}.${part(claims)}`;
  return `${content}.${base64url(await crypto.subtle.sign(ES256, key, text.encode(content)))}`;
}
