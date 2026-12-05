package dev.kbox.daemon.compiler

import java.lang.reflect.Field
import java.lang.reflect.Modifier

/**
 * Reads `@Argument`-annotated fields of a compiler arguments class hierarchy.
 *
 * Annotation attributes are looked up by name on [argumentAnnotation], so the extractor never links against
 * compiler classes and tolerates compilers whose annotation lacks some attributes (only `value` is required).
 */
object CompilerArgsExtractor {
    private const val DEFAULT_ARRAY_DELIMITER = ","

    fun extract(
        argumentsClass: Class<*>,
        argumentAnnotation: Class<out Annotation>,
        defaults: Any?
    ): List<CompilerArgInfo> {
        val byFlag = LinkedHashMap<String, CompilerArgInfo>()
        var current: Class<*>? = argumentsClass
        while (current != null && current != Any::class.java) {
            for (field in current.declaredFields) {
                if (Modifier.isStatic(field.modifiers)) continue
                val annotation = field.getAnnotation(argumentAnnotation) ?: continue
                val info = toArgInfo(field, annotation, argumentAnnotation, defaults) ?: continue
                byFlag.putIfAbsent(info.flag, info)
            }
            current = current.superclass
        }
        return byFlag.values.sortedBy { it.flag }
    }

    private fun toArgInfo(
        field: Field,
        annotation: Annotation,
        argumentAnnotation: Class<out Annotation>,
        defaults: Any?
    ): CompilerArgInfo? {
        val flag = annotation.attribute<String>(argumentAnnotation, "value")
            ?: throw IllegalArgumentException("${argumentAnnotation.name} has no 'value' attribute")
        if (flag.isBlank()) return null

        val delimiter = annotation.attribute<String>(argumentAnnotation, "delimiter").nullIfEmpty()
        return CompilerArgInfo(
            flag = flag,
            description = annotation.attribute<String>(argumentAnnotation, "description").orEmpty(),
            shortName = annotation.attribute<String>(argumentAnnotation, "shortName").nullIfEmpty(),
            deprecatedName = annotation.attribute<String>(argumentAnnotation, "deprecatedName").nullIfEmpty(),
            valueDescription = annotation.attribute<String>(argumentAnnotation, "valueDescription").nullIfEmpty(),
            delimiter = delimiter,
            isObsolete = annotation.attribute<Boolean>(argumentAnnotation, "isObsolete") ?: false,
            valueType = CompilerArgValueType.fromFieldType(field.type),
            category = CompilerArgCategory.fromFlag(flag),
            defaultValue = readDefault(field, defaults, delimiter)
        )
    }

    private inline fun <reified T> Annotation.attribute(annotationClass: Class<*>, name: String): T? {
        val method = try {
            annotationClass.getMethod(name)
        } catch (_: NoSuchMethodException) {
            return null
        }
        return method.invoke(this) as? T
    }

    private fun readDefault(field: Field, defaults: Any?, delimiter: String?): String? {
        if (defaults == null || !field.declaringClass.isInstance(defaults)) return null
        val value = try {
            field.isAccessible = true
            field.get(defaults)
        } catch (_: ReflectiveOperationException) {
            return null
        } catch (_: RuntimeException) {
            return null
        }
        return when (value) {
            null -> null
            is Array<*> -> value.joinToString(delimiter ?: DEFAULT_ARRAY_DELIMITER)
            else -> value.toString()
        }
    }

    private fun String?.nullIfEmpty(): String? = if (isNullOrEmpty()) null else this
}
