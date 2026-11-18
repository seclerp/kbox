package dev.kbox.daemon.grpc

import dev.kbox.daemon.compiler.CompilationMode
import dev.kbox.daemon.compiler.KotlinJsCompilerFacade
import dev.kbox.daemon.compiler.KotlinMonorepoRoot
import dev.kbox.daemon.compiler.buildModeArguments
import dev.kbox.daemon.proto.CompileRequest
import dev.kbox.daemon.proto.CompileResponse
import dev.kbox.daemon.proto.DaemonServiceGrpcKt
import dev.kbox.daemon.proto.LogLevel
import dev.kbox.daemon.proto.LogMessage
import dev.kbox.daemon.proto.LogsRequest
import dev.kbox.daemon.proto.compileResponse
import dev.kbox.daemon.proto.logMessage
import io.grpc.Status
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.asSharedFlow
import java.io.File

class DaemonServiceImpl(
    private val logFlow: MutableSharedFlow<LogMessage> = MutableSharedFlow(
        replay = 100,
        extraBufferCapacity = 1000,
        onBufferOverflow = BufferOverflow.DROP_OLDEST
    )
) : DaemonServiceGrpcKt.DaemonServiceCoroutineImplBase() {

    fun log(level: LogLevel, message: String) {
        val msg = logMessage {
            this.level = level
            this.message = message
        }
        logFlow.tryEmit(msg)
    }

    fun logDebug(message: String) = log(LogLevel.LOG_LEVEL_DEBUG, message)
    fun logInfo(message: String) = log(LogLevel.LOG_LEVEL_INFO, message)
    fun logWarn(message: String) = log(LogLevel.LOG_LEVEL_WARN, message)
    fun logError(message: String) = log(LogLevel.LOG_LEVEL_ERROR, message)

    override fun subscribeLogs(request: LogsRequest): Flow<LogMessage> {
        return logFlow.asSharedFlow()
    }

    override suspend fun compile(request: CompileRequest): CompileResponse {
        when (request.compilerVersionCase) {
            CompileRequest.CompilerVersionCase.FROM_SOURCES -> {
                val sourcesFolderPath = request.fromSources
                if (sourcesFolderPath.isBlank()) {
                    val errorMsg = "from_sources must not be blank"
                    logError(errorMsg)
                    throw Status.INVALID_ARGUMENT
                        .withDescription(errorMsg)
                        .asRuntimeException()
                }

                val sourcesDir = File(sourcesFolderPath)
                if (!sourcesDir.exists() || !sourcesDir.isDirectory) {
                    val errorMsg = "from_sources does not exist or is not a directory: $sourcesFolderPath"
                    logError(errorMsg)
                    throw Status.INVALID_ARGUMENT
                        .withDescription(errorMsg)
                        .asRuntimeException()
                }

                val mode = request.compiler.toModeOrNull()
                if (mode == null) {
                    val errorMsg = "compiler stage must be specified"
                    logError(errorMsg)
                    throw Status.INVALID_ARGUMENT
                        .withDescription(errorMsg)
                        .asRuntimeException()
                }

                if (request.inputsList.isEmpty()) {
                    val errorMsg = "inputs must not be empty"
                    logError(errorMsg)
                    throw Status.INVALID_ARGUMENT
                        .withDescription(errorMsg)
                        .asRuntimeException()
                }

                if (request.outputDir.isBlank()) {
                    val errorMsg = "output_dir must not be blank"
                    logError(errorMsg)
                    throw Status.INVALID_ARGUMENT
                        .withDescription(errorMsg)
                        .asRuntimeException()
                }

                if (mode == CompilationMode.KLIB_TO_JS && request.inputsList.size != 1) {
                    val errorMsg = "KLIB_TO_JS requires exactly one input, got ${request.inputsList.size}"
                    logError(errorMsg)
                    throw Status.INVALID_ARGUMENT
                        .withDescription(errorMsg)
                        .asRuntimeException()
                }

                val cwdFile = if (request.cwd.isNotBlank()) File(request.cwd) else File(".")
                fun resolveAgainstCwd(path: String): File {
                    val f = File(path)
                    return if (f.isAbsolute) f else File(cwdFile, path)
                }

                val inputFiles = request.inputsList.map { resolveAgainstCwd(it) }
                for (inputFile in inputFiles) {
                    if (!inputFile.exists()) {
                        val errorMsg = "Input file does not exist: ${inputFile.path}"
                        logError(errorMsg)
                        throw Status.INVALID_ARGUMENT
                            .withDescription(errorMsg)
                            .asRuntimeException()
                    }
                }

                val outputDirFile = resolveAgainstCwd(request.outputDir)

                val monorepoRoot = try {
                    KotlinMonorepoRoot(sourcesDir)
                } catch (e: Exception) {
                    val errorMsg = "Failed to resolve Kotlin distribution from '$sourcesFolderPath': ${e.message}"
                    logError(errorMsg)
                    throw Status.INVALID_ARGUMENT
                        .withDescription(errorMsg)
                        .withCause(e)
                        .asRuntimeException()
                }

                val jarUrls = try {
                    monorepoRoot.kotlincJarFiles
                } catch (e: Exception) {
                    val errorMsg = "Failed to locate kotlinc JARs in '$sourcesFolderPath': ${e.message}"
                    logError(errorMsg)
                    throw Status.INVALID_ARGUMENT
                        .withDescription(errorMsg)
                        .withCause(e)
                        .asRuntimeException()
                }

                val stdlibFile = try {
                    monorepoRoot.jsStdlibFile
                } catch (e: Exception) {
                    val errorMsg = "Failed to locate stdlib klib in '$sourcesFolderPath': ${e.message}"
                    logError(errorMsg)
                    throw Status.INVALID_ARGUMENT
                        .withDescription(errorMsg)
                        .withCause(e)
                        .asRuntimeException()
                }

                if (!outputDirFile.exists()) {
                    outputDirFile.mkdirs()
                }

                val stageArgs = buildModeArguments(
                    mode = mode,
                    inputs = inputFiles,
                    outputDir = outputDirFile,
                    stdlib = stdlibFile,
                    extraArgs = request.argsList
                )

                logInfo("Starting compilation stage $mode with from_sources: $sourcesFolderPath, inputs: ${inputFiles.map { it.path }}, outputDir: ${outputDirFile.path}, args: $stageArgs")

                val startTime = System.currentTimeMillis()
                val result = try {
                    KotlinJsCompilerFacade(jarUrls).use { facade ->
                        facade.compile(stageArgs)
                    }
                } catch (e: Exception) {
                    val errorMsg = "Compilation execution failed: ${e.message}"
                    logError(errorMsg)
                    throw Status.INTERNAL
                        .withDescription(errorMsg)
                        .withCause(e)
                        .asRuntimeException()
                }
                val elapsed = System.currentTimeMillis() - startTime

                logInfo("Compilation stage $mode finished in ${elapsed}ms with exit code: ${result.exitCode} (${result.exitCodeValue})")
                if (result.diagnostics.isNotEmpty()) {
                    logDebug("Diagnostics (${result.diagnostics.size}):\n" +
                        result.diagnostics.joinToString("\n") { "[${it.severity}] ${it.message}" })
                }

                return compileResponse {
                    exitCode = result.exitCode
                    exitCodeValue = result.exitCodeValue
                    stdout = result.output
                    timeMs = elapsed
                    result.diagnostics.forEach { diagnostics.add(it.toProto()) }
                }
            }

            CompileRequest.CompilerVersionCase.FROM_RELEASE -> {
                val errorMsg = "from_release compiler is not yet supported"
                logWarn(errorMsg)
                throw Status.UNIMPLEMENTED
                    .withDescription(errorMsg)
                    .asRuntimeException()
            }

            CompileRequest.CompilerVersionCase.COMPILERVERSION_NOT_SET, null -> {
                val errorMsg = "from_sources must be specified"
                logError(errorMsg)
                throw Status.INVALID_ARGUMENT
                    .withDescription(errorMsg)
                    .asRuntimeException()
            }
        }
    }
}
