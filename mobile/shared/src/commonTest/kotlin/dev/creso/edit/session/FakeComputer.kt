package dev.creso.edit.session

import dev.creso.edit.api.ApiRequest
import dev.creso.edit.api.ApiResponse
import dev.creso.edit.api.CallConnection
import dev.creso.edit.api.LiveConnection
import dev.creso.edit.api.NoAnswerException
import dev.creso.edit.api.ReadAloudConnection
import dev.creso.edit.api.Transport
import dev.creso.edit.call.FakeCallConnection
import dev.creso.edit.live.LiveSocket
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay

/** One end of a live connection whose other end is the test. */
internal class FakeConnection : LiveConnection {
    private val events = Channel<String>(Channel.UNLIMITED)
    private var code: Int? = null
    val sent = mutableListOf<String>()
    var isClosed = false
        private set

    fun emit(event: String) {
        events.trySend(event)
    }

    /** The computer or the network ends the connection. */
    fun drop(closeCode: Int? = null) {
        code = closeCode
        events.close()
    }

    override suspend fun receive(): String? = events.receiveCatching().getOrNull()

    override suspend fun send(text: String): Boolean {
        if (isClosed) return false
        sent.add(text)
        return true
    }

    override suspend fun closeCode(): Int? = code

    override fun close() {
        isClosed = true
        events.close()
    }
}

/** A CresoEdit with one project and one chat, as far as the tests need it. */
internal class FakeComputer(val name: String) {
    var reachable = true

    /** Whether nothing says that it is not reachable, like while the phone has no Wi-Fi yet. */
    var silent = false
    val tokens = mutableSetOf<String>()
    var code = "ABCD-EFGH-JKLM"
    val requests = mutableListOf<ApiRequest>()
    val connections = mutableListOf<FakeConnection>()

    /** Answers by `METHOD /path`, before the ones below. */
    val answers = mutableMapOf<String, ApiResponse>()

    /** Requests (`METHOD /path`) that arrive although their answer is lost, that many times. */
    val lostAnswers = mutableMapOf<String, Int>()

    /** Longest recording it says to take; `null` from an older one. */
    var dictationSeconds: Int? = 600

    /** How long each answer takes. */
    var answerMillis = 0L
    var chatText = "Hel"

    /** Whether it searches chats; an older CresoEdit does not. */
    var searches = true

    /** More fields of every opened chat, such as `, "supports_images": false`. */
    var chatDetails = ""

    /** More fields of `/me`, such as `, "file_mentions": true`. */
    var me = ""
    var workspaces = """[{"id":"w1","name":"shop"},{"id":"w2","name":"blog"}]"""
    /** Connections of Live calls. */
    val calls = mutableListOf<FakeCallConnection>()
    /** Replies that are read aloud. */
    val readings = mutableListOf<FakeReading>()
    /** The token each connection was opened with. */
    val owners = mutableMapOf<FakeConnection, String?>()
    private var pairings = 0

    /** Connects devices with each other; an older CresoEdit does not. */
    var host: FakeHost? = null

    val live: FakeConnection get() = connections.last { !it.isClosed }

    fun emit(event: String) = live.emit(event)

    /** Forgets one device. */
    fun revoke(token: String) {
        tokens.remove(token)
        connections.filter { !it.isClosed && owners[it] == token }.forEach { it.drop(LiveSocket.REVOKED_CLOSE_CODE) }
    }

    /** Forgets every device, like **Revoke** in the settings. */
    fun revokeAll() {
        tokens.clear()
        connections.filter { !it.isClosed }.forEach { it.drop(LiveSocket.REVOKED_CLOSE_CODE) }
    }

    fun requestsTo(path: String) = requests.filter { it.path == path }

    fun transport(token: String?): Transport = object : Transport {
        override suspend fun request(request: ApiRequest): ApiResponse {
            if (silent) awaitCancellation()
            if (!reachable) throw NoAnswerException()
            requests.add(request)
            if (answerMillis > 0) delay(answerMillis)
            val key = "${request.method} ${request.path}"
            val lost = lostAnswers[key] ?: 0
            if (lost > 0) {
                lostAnswers[key] = lost - 1
                throw NoAnswerException()
            }
            answers[key]?.let { return it }
            host?.takeIf { it.isOwn(request.path) }?.let { return it.answer(request, token) }
            if (request.path == "/api/v1/pair") return pair(request)
            if (token !in tokens) return ApiResponse(401, """{"error":"This device is not paired"}""")
            if (key == "POST /api/v1/logout") tokens.remove(token)
            return ApiResponse(200, answer(request.path, token))
        }

        override suspend fun openLive(): LiveConnection {
            if (silent) awaitCancellation()
            if (!reachable || token !in tokens) throw NoAnswerException()
            val connection = FakeConnection()
            connections.add(connection)
            owners[connection] = token
            connection.emit("""{"type":"resync","chat_deltas":true,"workspaces":$workspaces}""")
            return connection
        }

        override suspend fun openCall(): CallConnection {
            if (!reachable || token !in tokens) throw NoAnswerException()
            return FakeCallConnection().also(calls::add)
        }

        override suspend fun openReadAloud(path: String): ReadAloudConnection {
            if (!reachable || token !in tokens) throw NoAnswerException()
            return FakeReading(path).also(readings::add)
        }
    }

    private fun pair(request: ApiRequest): ApiResponse {
        if ("\"$code\"" !in request.body.toString()) return ApiResponse(400, """{"error":"This code is not valid"}""")
        pairings += 1
        val token = "$name-token-$pairings"
        tokens.add(token)
        return ApiResponse(200, """{"device_id":"d","device_label":"x","token":"$token"}""")
    }

    private fun answer(path: String, token: String?): String = when {
        path == "/api/v1/me" -> """{"api_version":1,"host_name":"$name","allow_approvals":true,"planned_messages":true,"read_aloud":true,"dictation_seconds":$dictationSeconds,"chat_search":$searches$me${host?.me(token).orEmpty()}}"""
        path.endsWith("/chats") -> """{"active":[${summary(path.split('/')[4])}],"archived":[],"providers":[]}"""
        path.endsWith("/git") -> """{"is_repo":true,"branch":"main"}"""
        path.endsWith("/routines") -> """{"routines":[]}"""
        path.endsWith("?live=1") -> chat(more = chatDetails)
        else -> "{}"
    }

    fun summary(workspace: String = "w1", chat: String = "c1", more: String = "") =
        """{"chat_id":"$chat","workspace_id":"$workspace","title":"Chat $chat","message_count":2$more}"""

    fun chat(base: String = "base-1", more: String = "") =
        """{"live_base":"$base","summary":${summary()},"messages":[{"id":1,"role":"User","text":"hi"},""" +
            """{"id":2,"role":"Assistant","text":"$chatText"}]$more}"""
}
