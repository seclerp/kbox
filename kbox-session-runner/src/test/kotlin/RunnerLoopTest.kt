package dev.kbox.session.runner

import kotlinx.serialization.decodeFromString
import kotlinx.serialization.json.decodeFromJsonElement
import java.io.BufferedReader
import java.io.ByteArrayOutputStream
import java.io.PrintStream
import java.io.StringReader
import java.io.StringWriter
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertSame
import kotlin.test.assertTrue

class RunnerLoopTest {

    private class CountingHandler : RunnerHandler {
        val seenThreads = mutableListOf<RunnerHandler>()

        override fun compile(params: CompileParams): CompileResult {
            seenThreads += this
            return CompileResult(exitCode = 0, diagnostics = emptyList(), stdout = "", timeMs = 1u)
        }
    }

    private class Run(val code: Int, val output: String, val errors: String)

    private fun run(input: String, handler: RunnerHandler): Run {
        val out = StringWriter()
        val err = ByteArrayOutputStream()
        val code = RunnerLoop(
            BufferedReader(StringReader(input)),
            out,
            RunnerDispatcher(handler),
            PrintStream(err, true, Charsets.UTF_8)
        ).run()
        return Run(code, out.toString(), err.toString(Charsets.UTF_8))
    }

    private fun request(id: Int, method: String = "compile"): String =
        """{"id":$id,"method":"$method","params":{"target":"JS","args":["a.kt"]}}"""

    private fun replies(output: String): List<ReplyEnvelope> =
        output.lines().filter { it.isNotEmpty() }.map { RunnerJson.decodeFromString<ReplyEnvelope>(it) }

    @Test
    fun twoRequestsGetTwoReplies() {
        val handler = CountingHandler()
        val run = run(request(1) + "\n" + request(2) + "\n", handler)

        assertEquals(0, run.code)
        assertTrue(run.output.endsWith("}\n"))
        assertEquals(2, run.output.count { it == '\n' })
        assertEquals(listOf(1u, 2u), replies(run.output).map { it.id })
        assertEquals(2, handler.seenThreads.size)
        assertSame(handler, handler.seenThreads[0])
        assertSame(handler, handler.seenThreads[1])
    }

    @Test
    fun unknownMethodStopsTheLoopWithExitCode2() {
        val run = run(request(1) + "\n" + request(2, "dump") + "\n" + request(3) + "\n", CountingHandler())

        assertEquals(2, run.code)
        assertEquals(listOf(1u), replies(run.output).map { it.id })
        assertEquals(1, run.output.count { it == '\n' })
        assertTrue(run.errors.isNotBlank(), "expected a reason on errors")
        assertEquals(1, run.errors.lines().count { it.isNotBlank() })
    }

    @Test
    fun badJsonReturns2() {
        val run = run("not json\n", CountingHandler())

        assertEquals(2, run.code)
        assertEquals("", run.output)
        assertTrue(run.errors.isNotBlank())
    }

    @Test
    fun emptyInputReturns0WithoutOutput() {
        val run = run("", CountingHandler())

        assertEquals(0, run.code)
        assertEquals("", run.output)
    }

    @Test
    fun handlerOutputIsRoutedAwayFromProtocol() {
        val fakeStderr = ByteArrayOutputStream()
        val router = StdoutRouter(fallback = fakeStderr)
        val stdout = PrintStream(router, true, Charsets.UTF_8)
        val handler = object : RunnerHandler {
            override fun compile(params: CompileParams): CompileResult {
                stdout.println("between-${params.args.single()}")
                val captured = router.capture {
                    stdout.println("in-call-${params.args.single()}")
                }
                return CompileResult(0, emptyList(), captured.text, 0u)
            }
        }

        val run = run(request(1) + "\n", handler)

        assertEquals(0, run.code)
        val lines = run.output.lines().filter { it.isNotEmpty() }
        assertEquals(1, lines.size)
        val result = RunnerJson.decodeFromJsonElement<CompileResult>(replies(run.output).single().result!!)
        assertEquals("in-call-a.kt${System.lineSeparator()}", result.stdout)
        assertEquals("between-a.kt${System.lineSeparator()}", fakeStderr.toString(Charsets.UTF_8))
        assertTrue(!run.output.contains("between-"))
    }
}
