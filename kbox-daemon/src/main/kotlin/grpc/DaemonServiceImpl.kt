package dev.kbox.daemon.grpc

import dev.kbox.daemon.compiler.CompilerTarget
import dev.kbox.daemon.compiler.KotlinJsCompilerFacade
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
        val target = request.compilerTarget.toTargetOrNull()
        if (target == null) {
            val errorMsg = "compiler_target must be specified"
            logError(errorMsg)
            throw Status.INVALID_ARGUMENT
                .withDescription(errorMsg)
                .asRuntimeException()
        }

        if (request.compilerJarFilesList.isEmpty()) {
            val errorMsg = "compiler_jar_files must not be empty"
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

        val jarUrls = request.compilerJarFilesList.map { path ->
            val jarFile = resolveAgainstCwd(path)
            if (!jarFile.exists() || !jarFile.isFile) {
                val errorMsg = "Compiler JAR file does not exist: ${jarFile.path}"
                logError(errorMsg)
                throw Status.INVALID_ARGUMENT
                    .withDescription(errorMsg)
                    .asRuntimeException()
            }
            jarFile.toURI().toURL()
        }.toTypedArray()

        if (request.argsList.isEmpty()) {
            val errorMsg = "args must not be empty"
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

        val outputDirFile = resolveAgainstCwd(request.outputDir)
        if (!outputDirFile.exists()) {
            outputDirFile.mkdirs()
        }

        logInfo("Starting compilation for target $target, outputDir: ${outputDirFile.path}")

        val args = request.argsList

        val startTime = System.currentTimeMillis()
        val result = try {
            when (target) {
                CompilerTarget.JS -> KotlinJsCompilerFacade(jarUrls).use { facade ->
                    facade.compile(args)
                }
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

        logInfo("Compilation finished in ${elapsed}ms with exit code: ${result.exitCode} (${result.exitCodeValue})")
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
}
