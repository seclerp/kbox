package dev.kbox.daemon.dynamic

@DynamicType("org.jetbrains.kotlin.cli.common.messages.MessageRenderer")
interface DynamicMessageRenderer {
    fun render(severity: Any, message: String, location: Any?): String
}