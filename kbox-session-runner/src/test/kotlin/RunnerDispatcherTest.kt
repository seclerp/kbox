package dev.kbox.session.runner

import kotlinx.serialization.SerializationException
import kotlinx.serialization.decodeFromString
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.decodeFromJsonElement
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotNull

class RunnerDispatcherTest {

    private class FakeHandler(private val result: CompileResult) : RunnerHandler {
        var received: CompileParams? = null

        override fun compile(params: CompileParams): CompileResult {
            received = params
            return result
        }
    }

    private class FailingHandler(private val failure: Throwable) : RunnerHandler {
        override fun compile(params: CompileParams): CompileResult = throw failure
    }

    private fun sample(name: String): String =
        assertNotNull(javaClass.getResource("/protocol/$name"), "missing sample $name").readText().trimEnd()

    @Test
    fun testCompileRequestIsDispatchedToHandler() {
        val request = RunnerJson.decodeFromString<RequestEnvelope>(sample("compile.request.json"))
        val resultLine = sample("compile.result.json")
        val expectedResult = RunnerJson.decodeFromJsonElement<CompileResult>(
            assertNotNull(RunnerJson.decodeFromString<ReplyEnvelope>(resultLine).result)
        )
        val handler = FakeHandler(expectedResult)

        val reply = RunnerDispatcher(handler).dispatch(request)

        assertEquals(
            CompileParams(
                WireTarget.Js,
                listOf(
                    "/tmp/kbox/sources/program/main.kt",
                    "-Xir-produce-klib-dir",
                    "-libraries",
                    "/kotlinc/lib/kotlin-stdlib-js.klib",
                    "-ir-output-dir",
                    "/tmp/kbox/build/klib",
                    "-ir-output-name",
                    "main"
                )
            ),
            handler.received
        )
        assertEquals(resultLine, RunnerJson.encodeToString(reply))
    }

    @Test
    fun testHandlerFailureBecomesErrorReply() {
        val request = RunnerJson.decodeFromString<RequestEnvelope>(sample("compile.request.json"))
        val dispatcher = RunnerDispatcher(FailingHandler(RuntimeException("Compilation execution failed: boom")))

        val reply = dispatcher.dispatch(request)

        assertEquals(sample("error.json"), RunnerJson.encodeToString(reply))
    }

    @Test
    fun testLinkageErrorBecomesErrorReply() {
        val request = RunnerJson.decodeFromString<RequestEnvelope>(sample("compile.request.json"))
        val dispatcher = RunnerDispatcher(FailingHandler(NoClassDefFoundError("Compilation execution failed: boom")))

        val reply = dispatcher.dispatch(request)

        assertEquals(sample("error.json"), RunnerJson.encodeToString(reply))
    }

    @Test
    fun testUnknownParamsKeyThrowsInsteadOfErrorReply() {
        val line = """{"id":1,"method":"compile","params":{"target":"JS","args":[],"extra":true}}"""
        val request = RunnerJson.decodeFromString<RequestEnvelope>(line)
        val dispatcher = RunnerDispatcher(FakeHandler(CompileResult(0, emptyList(), "", 0u)))

        assertFailsWith<SerializationException> {
            dispatcher.dispatch(request)
        }
    }
}
