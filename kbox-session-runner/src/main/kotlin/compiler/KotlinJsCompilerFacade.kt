package dev.kbox.session.runner.compiler

import dev.kbox.session.runner.dynamic.DynamicCompilerLocation
import dev.kbox.session.runner.dynamic.DynamicContext
import dev.kbox.session.runner.dynamic.DynamicK2JSCompiler
import dev.kbox.session.runner.dynamic.DynamicMessageCollector
import dev.kbox.session.runner.dynamic.DynamicMessageRenderer
import dev.kbox.session.runner.dynamic.DynamicParseCommandLineArguments
import java.net.URL
import java.net.URLClassLoader

class KotlinJsCompilerFacade(compilerJarUrls: Array<URL>): AutoCloseable {
    private val classLoader: URLClassLoader = URLClassLoader(compilerJarUrls, ClassLoader.getPlatformClassLoader())
    private val context: DynamicContext = DynamicContext(classLoader)
    private val compiler: DynamicK2JSCompiler = context.createInstance()
    private val parseCliArgs: DynamicParseCommandLineArguments = context.wrapStatic()
    private val emptyServices: Any = context.getStaticField("org.jetbrains.kotlin.config.Services", "EMPTY")
        ?: error("Services.EMPTY not found")
    private val plainFullPathsRenderer: DynamicMessageRenderer? = context.findClassOrNull("org.jetbrains.kotlin.cli.common.messages.MessageRenderer")?.let { rendererClass ->
        rendererClass.getField("PLAIN_FULL_PATHS").get(null)?.let { context.wrap(it) }
    }
    private val severityValueOfMethod = context.findClassOrNull("org.jetbrains.kotlin.cli.common.messages.CompilerMessageSeverity")
        ?.getMethod("valueOf", String::class.java)

    data class CompilationResult(
        val exitCode: String,
        val exitCodeValue: Int,
        val output: String,
        val diagnostics: List<CompilerDiagnostic> = emptyList()
    ) {
        val isSuccess: Boolean get() = exitCode == "OK" || exitCodeValue == 0
        val hasErrors: Boolean get() = !isSuccess || diagnostics.any { it.severity.isError }
    }

    fun compile(args: List<String>): CompilationResult {
        val diagnostics = mutableListOf<CompilerDiagnostic>()
        val outputLines = mutableListOf<String>()

        fun reportDiagnostic(severityName: String, message: String, locationFacade: DynamicCompilerLocation?, rawSeverity: Any? = null) {
            val severity = DiagnosticSeverity.fromSeverityName(severityName)
            val location = locationFacade?.let {
                DiagnosticLocation(
                    path = it.getPath(),
                    line = it.getLine(),
                    column = it.getColumn(),
                    lineEnd = it.getLineEnd(),
                    columnEnd = it.getColumnEnd(),
                    lineContent = it.getLineContent()
                )
            }
            diagnostics.add(CompilerDiagnostic(severity, message, location))

            var rendered: String? = null
            if (plainFullPathsRenderer != null) {
                try {
                    val severityParam = rawSeverity ?: severityValueOfMethod?.invoke(null, severityName)
                    if (severityParam != null) {
                        rendered = plainFullPathsRenderer.render(severityParam, message, locationFacade)
                    }
                } catch (_: Exception) {
                    rendered = null
                }
            }

            if (rendered == null) {
                rendered = if (location?.path != null) {
                    "${location.path}:${location.line}:${location.column}: ${severityName.lowercase()}: $message"
                } else {
                    "${severityName.lowercase()}: $message"
                }
            }
            if (rendered.isNotEmpty()) {
                outputLines.add(rendered)
            }
        }

        val collector = context.implementCallback<DynamicMessageCollector>(object : DynamicMessageCollector {
            override fun report(severity: Any, message: String, location: DynamicCompilerLocation?) {
                val severityName = (severity as? Enum<*>)?.name
                    ?: try { severity.javaClass.getMethod("name").invoke(severity) as String } catch (_: Exception) { severity.toString() }
                reportDiagnostic(severityName, message, location, severity)
            }

            override fun hasErrors(): Boolean = diagnostics.any { it.severity.isError }

            override fun clear() {
                diagnostics.clear()
                outputLines.clear()
            }
        })

        val arguments = compiler.createArguments()
        parseCliArgs.parseCommandLineArguments(args, arguments, false)

        try {
            val errorsField = arguments.javaClass.getField("errors")
            val errorsObj = errorsField.get(arguments)
            if (errorsObj != null) {
                val errorMessages = parseCliArgs.validateArgumentsAllErrors(errorsObj)
                if (!errorMessages.isNullOrEmpty()) {
                    for (err in errorMessages) {
                        reportDiagnostic("ERROR", err, null, null)
                    }
                    return CompilationResult(
                        exitCode = "COMPILATION_ERROR",
                        exitCodeValue = 1,
                        output = outputLines.joinToString("\n"),
                        diagnostics = diagnostics
                    )
                }
            }
        } catch (_: Exception) {
            // If argument errors check fails, proceed to exec
        }

        val exitCode = compiler.exec(collector, emptyServices, arguments)
        val outputText = outputLines.joinToString("\n")
        return CompilationResult(exitCode.name(), exitCode.getCode(), outputText, diagnostics)
    }

    override fun close() {
        classLoader.close()
    }
}