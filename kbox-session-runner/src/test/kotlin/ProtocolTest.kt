package dev.kbox.session.runner

import kotlinx.serialization.SerializationException
import kotlinx.serialization.decodeFromString
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.encodeToJsonElement
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotNull
import kotlin.test.assertNull

class ProtocolTest {

    private fun sample(name: String): String =
        assertNotNull(javaClass.getResource("/protocol/$name"), "missing sample $name").readText().trimEnd()

    @Test
    fun testCompileRequestRoundTrip() {
        val line = sample("compile.request.json")

        val envelope = RunnerJson.decodeFromString<RequestEnvelope>(line)
        assertEquals(1u, envelope.id)
        assertEquals(Method.Compile, envelope.method)

        val params = RunnerJson.decodeFromJsonElement<CompileParams>(envelope.params)
        assertEquals(WireTarget.Js, params.target)
        assertEquals(8, params.args.size)
        assertEquals("/tmp/kbox/sources/program/main.kt", params.args.first())

        val encoded = RunnerJson.encodeToString(
            RequestEnvelope(envelope.id, envelope.method, RunnerJson.encodeToJsonElement(params))
        )
        assertEquals(line, encoded)
    }

    @Test
    fun testCompileResultRoundTrip() {
        val line = sample("compile.result.json")

        val reply = RunnerJson.decodeFromString<ReplyEnvelope>(line)
        assertEquals(1u, reply.id)
        assertNull(reply.error)

        val result = RunnerJson.decodeFromJsonElement<CompileResult>(assertNotNull(reply.result))
        assertEquals(1, result.exitCode)
        assertEquals(3, result.diagnostics.size)
        assertNull(assertNotNull(result.diagnostics[1].location).lineContent)
        assertNull(result.diagnostics[2].location)
        assertEquals("héllo ✓\n", result.stdout)
        assertEquals(120u, result.timeMs)

        val encoded = RunnerJson.encodeToString(
            ReplyEnvelope(reply.id, RunnerJson.encodeToJsonElement(result))
        )
        assertEquals(line, encoded)
    }

    @Test
    fun testErrorReplyRoundTrip() {
        val line = sample("error.json")

        val reply = RunnerJson.decodeFromString<ReplyEnvelope>(line)
        assertNull(reply.result)
        assertEquals(WireError("Compilation execution failed: boom"), reply.error)

        val encoded = RunnerJson.encodeToString(reply)
        assertEquals(line, encoded)
    }

    @Test
    fun testUnknownEnvelopeKeyIsRejected() {
        val line = """{"id":1,"method":"compile","params":{"target":"JS","args":[]},"extra":true}"""

        assertFailsWith<SerializationException> {
            RunnerJson.decodeFromString<RequestEnvelope>(line)
        }
    }

    @Test
    fun testUnknownParamsKeyIsRejected() {
        val line = """{"target":"JS","args":[],"extra":true}"""

        assertFailsWith<SerializationException> {
            RunnerJson.decodeFromString<CompileParams>(line)
        }
    }

    @Test
    fun testUnknownMethodIsRejected() {
        val line = """{"id":1,"method":"dump","params":{}}"""

        assertFailsWith<SerializationException> {
            RunnerJson.decodeFromString<RequestEnvelope>(line)
        }
    }
}
