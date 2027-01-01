package dev.creso.edit.logic

/** The way the data to a computer takes, as far as it is known for sure. Only test builds with Smart Connect show it. */
sealed interface ConnectionPath {
    /** Straight to a computer in the same network. */
    data object LocalNetwork : ConnectionPath

    data object Tailscale : ConnectionPath

    /** To the address the user entered, somewhere else. */
    data object EnteredAddress : ConnectionPath

    /** Straight to the computer, through networks nobody knows, for example a VPN. */
    data object Direct : ConnectionPath

    /** Straight to the computer, over the internet. */
    data object Internet : ConnectionPath

    /** Encrypted through the relay with this [name]. */
    data class Relay(val name: String) : ConnectionPath

    /** Fits next to the name of a computer. */
    val label: String
        get() = when (this) {
            LocalNetwork -> "LAN"
            Tailscale -> "Tailscale"
            EnteredAddress -> "Address"
            Direct -> "Direct"
            Internet -> "Internet"
            is Relay -> "Relay"
        }

    val explained: String
        get() = when (this) {
            LocalNetwork -> "Connected straight to the computer in the same network."
            Tailscale -> "Connected straight to the computer through Tailscale."
            EnteredAddress -> "Connected through the address you entered."
            Direct -> "Connected straight to the computer through another network, for example a VPN."
            Internet -> "Connected straight to the computer over the internet, encrypted from one to the other."
            is Relay -> "Connected through the relay $name. It passes encrypted data on and cannot read it."
        }
}
