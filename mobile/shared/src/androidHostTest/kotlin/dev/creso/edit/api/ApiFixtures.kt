package dev.creso.edit.api

import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import java.io.File

/** What a real CresoEdit answered, recorded by `crates/creso-remote/src/server/tests/api_fixtures.rs`. */
internal object ApiFixtures {
    private val folder = File(checkNotNull(System.getProperty("creso.apiFixtures")))

    fun read(name: String): JsonObject = CresoJson.parseToJsonElement(File(folder, name).readText()).jsonObject

    private val answers = read("answers.json")

    /** The answer recorded under [name], for example `GET /api/v1/me`. */
    fun answer(name: String): ApiResponse {
        val answer = checkNotNull(answers[name]) { "nothing recorded for $name" }.jsonObject
        return ApiResponse(answer.getValue("status").jsonPrimitive.int, answer.getValue("body").toString())
    }
}

/** Answers with what was recorded, and keeps what was asked. */
internal class RecordedTransport : Transport {
    val requests = mutableListOf<ApiRequest>()

    /** Recorded name to answer with instead of the request's own. */
    var instead: String? = null

    override suspend fun request(request: ApiRequest): ApiResponse {
        requests.add(request)
        val name = instead ?: "${request.method} ${request.path}"
        return if (request.method == "GET" || instead != null) ApiFixtures.answer(name) else ApiResponse(202, """{"ok":true}""")
    }

    override suspend fun openLive(): LiveConnection = throw NoAnswerException()
}

internal fun JsonElement.field(key: String): JsonElement = jsonObject.getValue(key)
