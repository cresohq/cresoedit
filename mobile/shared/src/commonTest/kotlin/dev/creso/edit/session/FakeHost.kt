package dev.creso.edit.session

import dev.creso.edit.api.ApiRequest
import dev.creso.edit.api.ApiResponse
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/**
 * The part of a [computer] that connects the user's devices, with the rules of a real one: tickets
 * are for one client and work once, and only who paired by code may bring others.
 */
internal class FakeHost(val computer: FakeComputer, val address: String, private val others: List<FakeHost>) {
    val id = "host-of-$address"

    /** **Automatically connect my devices** in the settings. */
    var on = true

    /** Whether it reaches the other computers. */
    var reachesOthers = true

    /** Clients by what they call themselves, each with its token. */
    val clients = mutableMapOf<String, String>()

    /** Clients the user revoked. */
    val blocked = mutableSetOf<String>()
    private val byCode = mutableSetOf<String>()
    private val tickets = mutableMapOf<String, String>()
    private var made = 0

    private val known get() = others.filter { it !== this && id in it.clients }

    fun isOwn(path: String) = path == "/api/v1/pair" || path.startsWith("/api/v1/connect/")

    fun me(token: String?): String {
        if (!on || token !in byCode) return ""","host_id":"$id""""
        val computers = known.joinToString(",") { """{"host_id":"${it.id}","name":"${it.computer.name}"}""" }
        return ""","host_id":"$id","connect":{"computers":[$computers]}"""
    }

    /** Like **Revoke** in the settings. */
    fun revoke(client: String) {
        clients.remove(client)?.let(computer::revoke)
        blocked += client
    }

    fun answer(request: ApiRequest, token: String?): ApiResponse {
        val body = request.body!!.jsonObject
        fun text(key: String) = body[key]?.jsonPrimitive?.content
        if (request.path == "/api/v1/pair") return pair(text("code")!!, text("client_id"))
        val mayConnect = token in computer.tokens && token in byCode
        return when {
            !on -> refusal(403, "off")
            !mayConnect -> refusal(403, "not_allowed")
            request.path.endsWith("/tickets") -> ticket(text("client_id")!!)?.let {
                ApiResponse(200, """{"ticket":"$it","host_id":"$id","host_name":"${computer.name}"}""")
            } ?: refusal(403, "removed")
            request.path.endsWith("/offers") -> offer(
                text("host_id")!!, body["addresses"]!!.jsonArray.map { it.jsonPrimitive.content }, text("ticket")!!,
            )
            else -> join(text("host_id")!!, clients.entries.first { it.value == token }.key)
        }
    }

    private fun refusal(status: Int, code: String) = ApiResponse(status, """{"error":"No","code":"$code"}""")

    private fun ticket(client: String): String? {
        if (!on || client in blocked || clients[client] in byCode) return null
        made += 1
        return "$id-ticket-$made".also { tickets[it] = client }
    }

    /** Open connections of the token from before end a moment later. */
    private fun enter(client: String): String {
        clients.remove(client)?.let(computer.tokens::remove)
        made += 1
        return "$id-token-$made".also {
            clients[client] = it
            computer.tokens += it
        }
    }

    private fun pair(code: String, client: String?): ApiResponse {
        val isTicket = client != null && tickets[code] == client
        if (!isTicket && code != computer.code) return ApiResponse(401, """{"error":"Invalid or expired pairing code."}""")
        tickets.remove(code)
        val token = enter(client ?: "nameless")
        if (!isTicket) {
            blocked -= client.orEmpty()
            byCode += token
        }
        return ApiResponse(200, """{"token":"$token","host_id":"$id","connects":${on && !isTicket}}""")
    }

    private fun offer(host: String, addresses: List<String>, ticket: String): ApiResponse {
        val other = others.first { it.id == host }
        if (!reachesOthers || !other.computer.reachable) return ApiResponse(200, """{"connected":false}""")
        if (other.address !in addresses || other.tickets.remove(ticket) != id) return refusal(409, "refused")
        other.enter(id)
        return ApiResponse(200, """{"connected":true}""")
    }

    private fun join(host: String, client: String): ApiResponse {
        val other = known.find { it.id == host } ?: return refusal(404, "unknown")
        if (!other.computer.reachable) return refusal(503, "not_reachable")
        val ticket = other.ticket(client) ?: return refusal(409, "refused")
        return ApiResponse(
            200, """{"host_id":"$host","name":"${other.computer.name}","addresses":["${other.address}"],"ticket":"$ticket"}""",
        )
    }
}
