package dev.kbox.session.runner.dynamic

// Dynamic compiler interface contracts
@DynamicType("org.jetbrains.kotlin.cli.common.messages.CompilerMessageSourceLocation")
interface DynamicCompilerLocation {
    fun getPath(): String?
    fun getLine(): Int
    fun getColumn(): Int
    fun getLineEnd(): Int
    fun getColumnEnd(): Int
    fun getLineContent(): String?
}