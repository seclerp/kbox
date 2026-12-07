package dev.kbox.session.runner

import java.io.ByteArrayOutputStream
import java.io.PrintStream
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class StdoutRouterTest {

    private class StepFailure : RuntimeException("step failed")

    private val fallback = ByteArrayOutputStream()
    private val router = StdoutRouter(fallback)
    private val out = PrintStream(router, true, Charsets.UTF_8)

    @Test
    fun testOutputInsideCaptureGoesToTextOnly() {
        val captured = router.capture {
            out.print("inside")
            "value"
        }

        assertEquals("value", captured.value)
        assertEquals("inside", captured.text)
        assertFalse(fallback.toString(Charsets.UTF_8).contains("inside"))
    }

    @Test
    fun testOutputOutsideCaptureGoesToFallback() {
        out.print("before")
        router.capture { out.print("during") }
        out.print("after")

        assertEquals("beforeafter", fallback.toString(Charsets.UTF_8))
    }

    @Test
    fun testOutputFromOtherThreadDuringCaptureLandsInText() {
        val captured = router.capture {
            val thread = Thread { out.print("from thread") }
            thread.start()
            thread.join()
        }

        assertEquals("from thread", captured.text)
        assertEquals("", fallback.toString(Charsets.UTF_8))
    }

    @Test
    fun testPrintStreamCreatedBeforeCaptureWritesIntoLaterCaptures() {
        val first = router.capture { out.println("first") }
        val second = router.capture { out.println("second") }
        out.println("between")

        assertEquals("first" + System.lineSeparator(), first.text)
        assertEquals("second" + System.lineSeparator(), second.text)
        assertEquals("between" + System.lineSeparator(), fallback.toString(Charsets.UTF_8))
    }

    @Test
    fun testCaptureDeactivatesWhenBlockThrows() {
        assertFailsWith<StepFailure> {
            router.capture {
                out.print("lost")
                throw StepFailure()
            }
        }

        out.print("after failure")

        assertEquals("after failure", fallback.toString(Charsets.UTF_8))
    }

    @Test
    fun testNonAsciiTextSurvivesAsUtf8() {
        val captured = router.capture { out.print("héllo ✓") }

        assertEquals("héllo ✓", captured.text)
        assertTrue(fallback.size() == 0)
    }

    @Test
    fun testNestedCaptureThrows() {
        assertFailsWith<IllegalStateException> {
            router.capture {
                router.capture { }
            }
        }

        out.print("recovered")

        assertEquals("recovered", fallback.toString(Charsets.UTF_8))
    }
}
