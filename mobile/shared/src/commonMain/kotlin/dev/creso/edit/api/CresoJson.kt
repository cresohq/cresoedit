package dev.creso.edit.api

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNamingStrategy

/**
 * JSON of `/api/v1`. Computers can run another CresoEdit version than this app expects: unknown
 * fields are ignored, and unknown values of a field with a default become that default.
 */
@OptIn(ExperimentalSerializationApi::class)
val CresoJson: Json = Json {
    ignoreUnknownKeys = true
    coerceInputValues = true
    explicitNulls = false
    encodeDefaults = true
    namingStrategy = JsonNamingStrategy.SnakeCase
}
