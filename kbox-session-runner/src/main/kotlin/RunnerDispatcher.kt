package dev.kbox.session.runner

import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.encodeToJsonElement

interface RunnerHandler {
    fun compile(params: CompileParams): CompileResult
}

/**
 * Routes a request line to the [RunnerHandler] method of its [Method]. Malformed params are not turned
 * into an error reply: decoding throws, and the runner loop reports that as exit code 2.
 */
class RunnerDispatcher(private val handler: RunnerHandler) {

    fun dispatch(request: RequestEnvelope): ReplyEnvelope = when (request.method) {
        Method.Compile -> reply(request, handler::compile)
    }

    /**
     * Decodes the params as [P], runs [call] and wraps its result. A handler failure becomes an error reply,
     * including a [LinkageError] from an incompatible compiler jar.
     */
    private inline fun <reified P, reified R> reply(request: RequestEnvelope, call: (P) -> R): ReplyEnvelope {
        val params = RunnerJson.decodeFromJsonElement<P>(request.params)
        val result = try {
            call(params)
        } catch (e: Exception) {
            return failure(request, e)
        } catch (e: LinkageError) {
            return failure(request, e)
        }
        return ReplyEnvelope(request.id, result = RunnerJson.encodeToJsonElement(result))
    }

    private fun failure(request: RequestEnvelope, e: Throwable): ReplyEnvelope =
        ReplyEnvelope(request.id, error = WireError(e.message ?: e.javaClass.name))
}
