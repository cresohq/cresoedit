package dev.creso.edit.logic

/** A scanned or typed pairing link: where CresoEdit runs and the one-time code. */
data class PairingLink(val address: String, val code: String)

/** Addresses of computers, as typed or scanned. */
object Address {
    private const val DEFAULT_PORT = 4789
    private const val CODE_LENGTH = 12

    /** Reads the QR code of Settings → Remote: `<address>/?pair=<code>`. */
    fun parsePairingLink(text: String): PairingLink? {
        val trimmed = text.trim()
        if (!trimmed.startsWith("http://", ignoreCase = true) && !trimmed.startsWith("https://", ignoreCase = true)) {
            return null
        }
        val query = trimmed.substringAfter('?', "").substringBefore('#')
        val code = query.split('&').firstOrNull { it.startsWith("pair=") }?.removePrefix("pair=")
        if (code.isNullOrEmpty()) return null
        return PairingLink(normalize(trimmed.substringBefore('?')) ?: return null, code)
    }

    /**
     * `http://host:port` of a typed address, or `null` when it is none. A bare local host gets
     * `http` and CresoEdit's port, a bare domain `https`.
     */
    fun normalize(typed: String): String? {
        val text = typed.trim()
        val scheme = text.substringBefore("://", "").lowercase()
        if (scheme.isNotEmpty() && scheme != "http" && scheme != "https") return null
        val authority = (if (scheme.isEmpty()) text else text.substringAfter("://"))
            .substringBefore('/').substringBefore('?').substringBefore('#').lowercase()
        val host = hostOf(authority)
        if (!isHost(host)) return null
        val port = authority.removePrefix(host).removePrefix(":")
        if (port.isNotEmpty() && port.toIntOrNull() !in 1..65535) return null
        if (scheme.isNotEmpty()) return "$scheme://$authority".removeSuffix(":")
        if (!isLocal(host)) return "https://$authority"
        return if (port.isEmpty()) "http://$host:$DEFAULT_PORT" else "http://$authority"
    }

    /** [address] as a person would type it: without its scheme, unless that would lead elsewhere. */
    fun typed(address: String): String =
        address.substringAfter("://").takeIf { normalize(it) == address } ?: address

    /** Whether [address] leads to a device in the local network, as far as its name tells. */
    fun isLocalAddress(address: String): Boolean =
        address.startsWith("http") && isLocal(hostOf(address.substringAfter("://").substringBefore('/')))

    /** Formats a typed one-time code as `XXXX-XXXX-XXXX`. */
    fun formatCode(typed: String): String =
        typed.uppercase().filter { it in 'A'..'Z' || it in '0'..'9' }.take(CODE_LENGTH).chunked(4).joinToString("-")

    private fun hostOf(authority: String): String =
        if (authority.startsWith("[")) authority.substringBefore(']') + "]" else authority.substringBefore(':')

    private fun isHost(host: String): Boolean {
        if (host.startsWith("[")) return host.length > 3 && host.drop(1).dropLast(1).all { it in "0123456789abcdef:.%" }
        return host.isNotEmpty() && host.all { it.isLetterOrDigit() || it in "-._" } &&
            !host.startsWith('.') && !host.endsWith('.')
    }

    private fun isLocal(host: String): Boolean {
        if (host.startsWith("[")) {
            return listOf("[fe8", "[fe9", "[fea", "[feb", "[fc", "[fd").any { host.startsWith(it) } || host == "[::1]"
        }
        val parts = host.split('.').map { it.toIntOrNull() }
        if (parts.size == 4 && parts.all { it != null && it in 0..255 }) {
            val (a, b) = parts.map { it ?: 0 }
            return a == 10 || a == 127 || (a == 172 && b in 16..31) || (a == 192 && b == 168) ||
                (a == 169 && b == 254) || (a == 100 && b in 64..127)
        }
        return '.' !in host || LOCAL_SUFFIXES.any { host.endsWith(it) }
    }

    private val LOCAL_SUFFIXES = listOf(".local", ".lan", ".home", ".internal", ".home.arpa", ".fritz.box")
}
