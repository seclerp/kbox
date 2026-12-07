package dev.kbox.session.runner

import kotlinx.serialization.SerializationException
import kotlinx.serialization.decodeFromString
import kotlinx.serialization.encodeToString
import java.io.BufferedReader
import java.io.PrintStream
import java.io.Writer

/**
 * Serves one JSON request per input line with one reply line each, until EOF. Returns the process exit code:
 * 0 at EOF, 2 when a line can't be decoded. Write failures propagate.
 */
class RunnerLoop(
    private val input: BufferedReader,
    private val output: Writer,
    private val dispatcher: RunnerDispatcher,
    private val errors: PrintStream = System.err
) {

    fun run(): Int {
        while (true) {
            val line = input.readLine() ?: return 0
            val reply = try {
                dispatcher.dispatch(RunnerJson.decodeFromString<RequestEnvelope>(line))
            } catch (e: SerializationException) {
                return malformed(e)
            } catch (e: IllegalArgumentException) {
                return malformed(e)
            }
            output.write(RunnerJson.encodeToString(reply))
            output.write("\n")
            output.flush()
        }
    }

    private fun malformed(e: Exception): Int {
        errors.println("Malformed request: ${e.message?.lineSequence()?.firstOrNull() ?: e.javaClass.name}")
        return 2
    }
}
