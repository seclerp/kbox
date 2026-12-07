package dev.kbox.session.runner.dynamic

@DynamicType("org.jetbrains.kotlin.cli.common.messages.MessageCollector")
interface DynamicMessageCollector {
    fun report(severity: Any, message: String, location: DynamicCompilerLocation?)
    fun hasErrors(): Boolean
    fun clear()
}