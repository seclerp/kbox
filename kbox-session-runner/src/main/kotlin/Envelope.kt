package dev.kbox.session.runner

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement

/**
 * A request line: `{"id","method","params"}`. `params` stays raw until the method is known.
 */
@Serializable
data class RequestEnvelope(val id: UInt, val method: Method, val params: JsonElement)

/**
 * A reply line: `{"id","result"}` or `{"id","error"}`. Exactly one of `result` and `error` is set.
 */
@Serializable
data class ReplyEnvelope(val id: UInt, val result: JsonElement? = null, val error: WireError? = null)
