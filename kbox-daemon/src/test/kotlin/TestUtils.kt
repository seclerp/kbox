package dev.kbox.daemon

import dev.kbox.daemon.compiler.KotlinJsCompilerFacade
import dev.kbox.daemon.compiler.KotlinMonorepoRoot

fun createLocalSnapshotJsCompiler(root: KotlinMonorepoRoot): KotlinJsCompilerFacade {
    return KotlinJsCompilerFacade(root.kotlincJarFiles)
}
