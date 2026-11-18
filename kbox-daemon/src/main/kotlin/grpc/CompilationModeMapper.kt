package dev.kbox.daemon.grpc

import dev.kbox.daemon.compiler.CompilationMode
import dev.kbox.daemon.proto.Compiler

fun Compiler.toModeOrNull(): CompilationMode? = when (this) {
    Compiler.KT_TO_JS_KLIB -> CompilationMode.KT_TO_JS_KLIB
    Compiler.KLIB_TO_JS -> CompilationMode.KLIB_TO_JS
    Compiler.COMPILER_UNSPECIFIED, Compiler.UNRECOGNIZED -> null
}
