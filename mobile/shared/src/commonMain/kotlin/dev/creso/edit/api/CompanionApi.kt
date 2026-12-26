package dev.creso.edit.api

import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.withContext
import kotlinx.serialization.DeserializationStrategy
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.encodeToJsonElement
import kotlinx.serialization.serializer

/** A request that failed. [status] is `null` when the computer did not answer at all. */
class ApiException(message: String, val status: Int?) : Exception(message) {
    /**
     * Without a status, or with 503/504, the computer did not answer in time: the request may or
     * may not have arrived.
     */
    val isUnanswered: Boolean get() = status == null || status == 503 || status == 504
}

/** A chat as the computer sent it, and the ID to follow its changes from. */
class LoadedChat(val raw: JsonObject, val base: String?)

/** `/api/v1` of one computer. Parsing runs on [work]. */
class CompanionApi(private val transport: Transport, private val work: CoroutineDispatcher) {
    suspend fun pair(code: String, deviceLabel: String?): PairResponse =
        post("/api/v1/pair", PairRequest(code, deviceLabel))

    suspend fun logout() = command("POST", "/api/v1/logout")

    suspend fun me(): Me = get("/api/v1/me")

    suspend fun themes(): List<HostTheme> = get<ThemeList>("/api/v1/themes").themes

    /** Limits of every agent account; the computer reads old values again in the background. */
    suspend fun accountUsage(): List<AccountUsage> =
        get<AccountUsageResponse>("/api/v1/usage").accounts

    suspend fun refreshAccountUsage(): List<AccountUsage> =
        call(serializer<AccountUsageResponse>(), "POST", "/api/v1/usage/refresh").accounts

    suspend fun workspaceChats(workspace: String): WorkspaceChats = get("${workspacePath(workspace)}/chats")

    suspend fun workspaceGit(workspace: String): GitOverview = get("${workspacePath(workspace)}/git")

    suspend fun workspaceRoutines(workspace: String): List<Routine> =
        get<RoutinesResponse>("${workspacePath(workspace)}/routines").routines

    suspend fun providerModels(workspace: String, provider: String): ProviderModels =
        get("${workspacePath(workspace)}/providers/${escape(provider)}/models")

    suspend fun chat(workspace: String, chat: String): LoadedChat {
        val raw = call(JsonObject.serializer(), "GET", "${chatPath(workspace, chat)}?live=1")
        val base = (raw["live_base"] as? JsonPrimitive)?.contentOrNull
        return LoadedChat(JsonObject(raw - "live_base"), base)
    }

    suspend fun createChat(workspace: String, request: CreateChatRequest) =
        command("POST", "${workspacePath(workspace)}/chats", request)

    suspend fun sendPrompt(workspace: String, chat: String, request: SendPromptRequest) =
        command("POST", "${chatPath(workspace, chat)}/prompt", request)

    suspend fun sendQueuedNow(workspace: String, chat: String, prompt: Long) =
        command("POST", "${chatPath(workspace, chat)}/queue/$prompt/send")

    suspend fun steerQueued(workspace: String, chat: String, prompt: Long) =
        command("POST", "${chatPath(workspace, chat)}/queue/$prompt/steer")

    suspend fun editQueued(workspace: String, chat: String, prompt: Long, edit: EditPromptRequest) =
        command("PATCH", "${chatPath(workspace, chat)}/queue/$prompt", edit)

    suspend fun removeQueued(workspace: String, chat: String, prompt: Long) =
        command("DELETE", "${chatPath(workspace, chat)}/queue/$prompt")

    suspend fun schedule(workspace: String, chat: String, request: SchedulePromptRequest) =
        command("POST", "${chatPath(workspace, chat)}/scheduled", request)

    suspend fun sendScheduledNow(workspace: String, chat: String, prompt: Long) =
        command("POST", "${chatPath(workspace, chat)}/scheduled/$prompt/send")

    suspend fun removeScheduled(workspace: String, chat: String, prompt: Long) =
        command("DELETE", "${chatPath(workspace, chat)}/scheduled/$prompt")

    suspend fun cancelTurn(workspace: String, chat: String) =
        command("POST", "${chatPath(workspace, chat)}/cancel")

    suspend fun stopBackgroundTask(workspace: String, chat: String, task: String) =
        command("POST", "${chatPath(workspace, chat)}/background/stop", StopTaskRequest(task))

    suspend fun cancelWakeup(workspace: String, chat: String) =
        command("POST", "${chatPath(workspace, chat)}/wakeup/cancel")

    suspend fun cancelUsageLimitContinue(workspace: String, chat: String) =
        command("POST", "${chatPath(workspace, chat)}/usage-limit/cancel")

    suspend fun answerPermission(workspace: String, chat: String, answer: PermissionAnswer) =
        command("POST", "${chatPath(workspace, chat)}/permission", answer)

    suspend fun answerPlan(workspace: String, chat: String, answer: PlanAnswer) =
        command("POST", "${chatPath(workspace, chat)}/plan", answer)

    suspend fun setOption(workspace: String, chat: String, request: SetOptionRequest) =
        command("POST", "${chatPath(workspace, chat)}/config", request)

    suspend fun switchAccount(workspace: String, chat: String, request: SwitchAccountRequest) =
        command("POST", "${chatPath(workspace, chat)}/account", request)

    suspend fun switchProvider(workspace: String, chat: String, provider: String) =
        command("POST", "${chatPath(workspace, chat)}/provider", SwitchProviderRequest(provider))

    suspend fun restore(workspace: String, chat: String) =
        command("POST", "${chatPath(workspace, chat)}/restore")

    suspend fun archive(workspace: String, chat: String) =
        command("POST", "${chatPath(workspace, chat)}/archive")

    suspend fun setMarked(workspace: String, chat: String, marked: Boolean) =
        command("POST", "${chatPath(workspace, chat)}/mark", MarkRequest(marked))

    private suspend inline fun <reified T> get(path: String): T = call(serializer<T>(), "GET", path)

    private suspend inline fun <reified B, reified T> post(path: String, body: B): T =
        call(serializer<T>(), "POST", path, withContext(work) { CresoJson.encodeToJsonElement(body) })

    private suspend fun command(method: String, path: String) {
        send(method, path, null)
    }

    private suspend inline fun <reified B> command(method: String, path: String, body: B) {
        send(method, path, withContext(work) { CresoJson.encodeToJsonElement(body) })
    }

    private suspend fun <T> call(
        result: DeserializationStrategy<T>,
        method: String,
        path: String,
        body: JsonElement? = null,
    ): T {
        val response = send(method, path, body)
        return withContext(work) {
            try {
                CresoJson.decodeFromString(result, response.body)
            } catch (_: SerializationException) {
                throw ApiException(NOT_CRESOEDIT, response.status)
            }
        }
    }

    /** Sends a request and returns its answer, or throws [ApiException] unless it succeeded. */
    private suspend fun send(method: String, path: String, body: JsonElement?): ApiResponse {
        val response = try {
            transport.request(ApiRequest(method, path, body))
        } catch (_: NoAnswerException) {
            throw ApiException(NO_ANSWER, null)
        }
        if (response.status in 200..299) return response
        if (response.status in 300..399 && response.location != null) {
            throw ApiException("This address forwards to ${response.location}. Use that address.", response.status)
        }
        throw ApiException(errorText(response), response.status)
    }

    private fun errorText(response: ApiResponse): String {
        val message = try {
            (CresoJson.parseToJsonElement(response.body) as? JsonObject)?.get("error") as? JsonPrimitive
        } catch (_: SerializationException) {
            null
        }
        return message?.contentOrNull ?: "Request failed (${response.status})"
    }

    companion object {
        const val NO_ANSWER = "No answer from CresoEdit."
        const val NOT_CRESOEDIT = "The answer from this address is not from CresoEdit."

        private fun workspacePath(workspace: String) = "/api/v1/workspaces/${escape(workspace)}"

        private fun chatPath(workspace: String, chat: String) = "${workspacePath(workspace)}/chats/${escape(chat)}"

        private val UNRESERVED = ('a'..'z') + ('A'..'Z') + ('0'..'9') + listOf('-', '_', '.', '~')

        /** Percent-encodes one part of a path. */
        internal fun escape(part: String): String = buildString {
            for (byte in part.encodeToByteArray()) {
                val char = byte.toInt().toChar()
                if (char in UNRESERVED) {
                    append(char)
                } else {
                    append('%')
                    append((byte.toInt() and 0xFF).toString(16).uppercase().padStart(2, '0'))
                }
            }
        }
    }
}
