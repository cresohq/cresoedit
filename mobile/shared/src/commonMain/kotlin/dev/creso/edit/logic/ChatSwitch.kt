package dev.creso.edit.logic

import dev.creso.edit.api.ChatHead
import dev.creso.edit.api.SwitchAccountRequest
import dev.creso.edit.api.SwitchOptions

/** One row of the account sheet. [request] is `null` for the current choice. */
data class AccountRow(
    val label: String,
    val current: Boolean,
    val enabled: Boolean,
    val request: SwitchAccountRequest?,
    /** The rows for the sign-in or the API key get a heading of their own. */
    val signIn: Boolean = false,
)

/** Provider and account controls of an open chat (`web/chat_switch.js`). */
object ChatSwitch {
    /** `null` for archived chats and computers that send none. */
    fun options(head: ChatHead): SwitchOptions? = head.switch.takeUnless { head.summary.archived }

    fun accountLabel(head: ChatHead): String {
        val options = options(head)
        val current = options?.accounts?.find { it.current }?.label.orEmpty()
        val name = current.ifEmpty { head.summary.profileLabel }.ifEmpty { "Account" }
        return if (options?.apiKey?.usesApiKey == true) "$name · API key" else name
    }

    fun hasAccountChoice(options: SwitchOptions): Boolean =
        options.accounts.isNotEmpty() || options.apiKey != null

    fun accountRows(options: SwitchOptions): List<AccountRow> = buildList {
        for (account in options.accounts) {
            add(
                AccountRow(
                    label = account.label,
                    current = account.current,
                    enabled = true,
                    request = SwitchAccountRequest(profileId = account.id).takeUnless { account.current },
                ),
            )
        }
        val key = options.apiKey ?: return@buildList
        add(
            AccountRow(
                label = "Account sign-in",
                current = !key.usesApiKey,
                enabled = true,
                request = SwitchAccountRequest(useApiKey = false).takeIf { key.usesApiKey },
                signIn = true,
            ),
        )
        add(
            AccountRow(
                label = key.keyLabel.ifEmpty { "API key" },
                current = key.usesApiKey,
                enabled = key.keyAvailable || key.usesApiKey,
                request = SwitchAccountRequest(useApiKey = true).takeUnless { key.usesApiKey },
                signIn = true,
            ),
        )
    }
}
