package dev.kbox.session.runner

import com.github.ajalt.clikt.core.CliktCommand
import com.github.ajalt.clikt.parameters.options.option
import com.github.ajalt.clikt.parameters.options.required
import dev.kbox.session.runner.compiler.KotlinJsCompilerFacade
import dev.kbox.session.runner.CompilerRunnerHandler
import dev.kbox.session.runner.RunnerDispatcher
import dev.kbox.session.runner.RunnerLoop
import dev.kbox.session.runner.StdoutRouter
import java.io.BufferedReader
import java.io.File
import java.io.FileDescriptor
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.InputStream
import java.io.PrintStream
import java.io.Writer
import kotlin.system.exitProcess

class SessionRunnerCli(
    private val protocolIn: BufferedReader,
    private val protocolOut: Writer,
    private val router: StdoutRouter
) : CliktCommand(name = "kbox-session-runner") {
    private val compilerClasspath: String by option(
        "--compiler-classpath",
        help = "Compiler jars, separated by the platform path separator"
    ).required()

    override fun run() {
        val jars = compilerClasspath.split(File.pathSeparator).filter { it.isNotEmpty() }.map(::File)
        val missing = jars.firstOrNull { !it.isFile }
        if (jars.isEmpty() || missing != null) {
            System.err.println("Invalid --compiler-classpath: " + (missing?.let { "not a file: $it" } ?: "empty"))
            exitProcess(1)
        }
        val facade = try {
            KotlinJsCompilerFacade(jars.map { it.toURI().toURL() }.toTypedArray())
        } catch (e: Exception) {
            System.err.println("Failed to create the compiler facade: ${e.message ?: e.javaClass.name}")
            exitProcess(1)
        }
        val code = facade.use {
            RunnerLoop(protocolIn, protocolOut, RunnerDispatcher(CompilerRunnerHandler(it, router))).run()
        }
        exitProcess(code)
    }
}

fun main(args: Array<String>) {
    // stdout is the protocol channel. The writer wraps the fd directly, so a broken pipe throws instead of
    // being swallowed by PrintStream; everything else printed to System.out is routed away from the protocol.
    val protocolIn = FileInputStream(FileDescriptor.`in`).bufferedReader(Charsets.UTF_8)
    val protocolOut = FileOutputStream(FileDescriptor.out).bufferedWriter(Charsets.UTF_8)
    System.setIn(InputStream.nullInputStream())
    val router = StdoutRouter(fallback = System.err)
    System.setOut(PrintStream(router, true, Charsets.UTF_8))

    SessionRunnerCli(protocolIn, protocolOut, router).main(args)
}
