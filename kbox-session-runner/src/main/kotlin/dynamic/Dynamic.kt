package dev.kbox.session.runner.dynamic

import java.lang.reflect.InvocationHandler
import java.lang.reflect.Method
import java.lang.reflect.Proxy

/**
 * Maps a strongly-typed Kotlin interface to a dynamically loaded class or interface by full name.
 */
@Target(AnnotationTarget.CLASS)
@Retention(AnnotationRetention.RUNTIME)
annotation class DynamicType(val className: String)

/**
 * Customizes method binding when the target method name or signature differs from the interface method name,
 * or specifies whether the method is static.
 */
@Target(AnnotationTarget.FUNCTION, AnnotationTarget.PROPERTY_GETTER, AnnotationTarget.PROPERTY_SETTER)
@Retention(AnnotationRetention.RUNTIME)
annotation class DynamicMethod(val name: String = "", val isStatic: Boolean = false)

/**
 * Accesses a static or instance field on the dynamic target.
 */
@Target(AnnotationTarget.FUNCTION, AnnotationTarget.PROPERTY_GETTER, AnnotationTarget.PROPERTY_SETTER)
@Retention(AnnotationRetention.RUNTIME)
annotation class DynamicField(val name: String = "", val isStatic: Boolean = false)

/**
 * Manages dynamic proxying across ClassLoader boundaries.
 */
class DynamicContext(val classLoader: ClassLoader) {

    /**
     * Resolves the target `Class<*>` for an interface annotated with `@DynamicType`.
     */
    fun findClass(interfaceClass: Class<*>): Class<*> {
        val annotation = interfaceClass.getAnnotation(DynamicType::class.java)
            ?: error("Interface ${interfaceClass.name} is missing @DynamicType annotation")
        return Class.forName(annotation.className, true, classLoader)
    }

    fun findClass(className: String): Class<*> = Class.forName(className, true, classLoader)

    fun findClassOrNull(className: String): Class<*>? = try {
        Class.forName(className, true, classLoader)
    } catch (_: ClassNotFoundException) {
        null
    }

    inline fun <reified T : Any> findClass(): Class<*> = findClass(T::class.java)

    /**
     * Instantiates the class mapped to [T] with matching constructor parameters and returns a dynamic facade.
     */
    inline fun <reified T : Any> createInstance(vararg args: Any?): T {
        return createInstance(T::class.java, *args)
    }

    @Suppress("UNCHECKED_CAST")
    fun <T : Any> createInstance(interfaceClass: Class<T>, vararg args: Any?): T {
        val targetClass = findClass(interfaceClass)
        val unwrappedArgs = args.map { unwrapTarget(it) }.toTypedArray()
        
        val constructor = targetClass.constructors.firstOrNull { ctor ->
            ctor.parameterCount == unwrappedArgs.size &&
                    ctor.parameterTypes.zip(unwrappedArgs).all { (paramType, arg) ->
                        arg == null || isAssignable(paramType, arg.javaClass)
                    }
        } ?: error("No matching constructor found on ${targetClass.name} for arguments: ${unwrappedArgs.map { it?.javaClass?.name }}")

        val instance = constructor.newInstance(*unwrappedArgs)
        return wrap(interfaceClass, instance)
    }

    /**
     * Wraps an existing target object into a strongly-typed dynamic facade [T].
     */
    inline fun <reified T : Any> wrap(target: Any): T = wrap(T::class.java, target)

    @Suppress("UNCHECKED_CAST")
    fun <T : Any> wrap(interfaceClass: Class<T>, target: Any): T {
        val rawTarget = unwrapTarget(target) ?: target
        return Proxy.newProxyInstance(
            interfaceClass.classLoader,
            arrayOf(interfaceClass, DynamicFacade::class.java),
            DynamicInvocationHandler(this, rawTarget)
        ) as T
    }

    /**
     * Creates a static facade for static methods/fields declared on the class mapped to [T].
     */
    inline fun <reified T : Any> wrapStatic(): T = wrapStatic(T::class.java)

    @Suppress("UNCHECKED_CAST")
    fun <T : Any> wrapStatic(interfaceClass: Class<T>): T {
        val targetClass = findClass(interfaceClass)
        return Proxy.newProxyInstance(
            interfaceClass.classLoader,
            arrayOf(interfaceClass, DynamicFacade::class.java),
            DynamicInvocationHandler(this, targetClass)
        ) as T
    }

    /**
     * Creates an instance of a target ClassLoader interface that delegates method calls
     * to the provided local [handlerObject] (e.g. for implementing listener/collector callbacks).
     */
    inline fun <reified T : Any> implementCallback(handlerObject: Any): Any {
        val targetClass = findClass<T>()
        return implementCallback(targetClass, handlerObject)
    }

    fun implementCallback(targetInterface: Class<*>, handlerObject: Any): Any {
        require(targetInterface.isInterface) { "${targetInterface.name} must be an interface to implement callback" }
        return Proxy.newProxyInstance(
            classLoader,
            arrayOf(targetInterface),
            CallbackInvocationHandler(this, handlerObject)
        )
    }

    /**
     * Gets a static field value from a dynamically resolved class.
     */
    inline fun <reified T : Any> getStaticField(fieldName: String): Any? {
        val targetClass = findClass<T>()
        return targetClass.getField(fieldName).get(null)
    }

    fun getStaticField(className: String, fieldName: String): Any? {
        val targetClass = findClass(className)
        return targetClass.getField(fieldName).get(null)
    }

    /**
     * Unwraps a dynamic facade if passed as an argument, retrieving the underlying dynamic instance.
     */
    fun unwrapTarget(obj: Any?): Any? {
        if (obj == null) return null
        if (Proxy.isProxyClass(obj.javaClass)) {
            val handler = Proxy.getInvocationHandler(obj)
            if (handler is DynamicInvocationHandler) {
                return handler.target
            }
        }
        return obj
    }

    fun isAssignable(targetType: Class<*>, argType: Class<*>): Boolean {
        if (targetType.isAssignableFrom(argType)) return true
        val boxed = when (targetType) {
            Boolean::class.javaPrimitiveType -> Boolean::class.javaObjectType
            Byte::class.javaPrimitiveType -> Byte::class.javaObjectType
            Char::class.javaPrimitiveType -> Char::class.javaObjectType
            Short::class.javaPrimitiveType -> Short::class.javaObjectType
            Int::class.javaPrimitiveType -> Int::class.javaObjectType
            Long::class.javaPrimitiveType -> Long::class.javaObjectType
            Float::class.javaPrimitiveType -> Float::class.javaObjectType
            Double::class.javaPrimitiveType -> Double::class.javaObjectType
            else -> targetType
        }
        return boxed.isAssignableFrom(argType)
    }
}

/**
 * Marker interface exposed on all wrapped dynamic facades to access the underlying target.
 */
interface DynamicFacade {
    val dynamicTarget: Any
}

/**
 * Handles invocations from local facade interfaces to target dynamic objects.
 */
class DynamicInvocationHandler(
    private val context: DynamicContext,
    val target: Any
) : InvocationHandler {

    override fun invoke(proxy: Any, method: Method, args: Array<out Any?>?): Any? {
        // Built-in methods
        when (method.name) {
            "getDynamicTarget" -> return target
            "toString" -> return "DynamicFacade[target=$target]"
            "hashCode" -> return target.hashCode()
            "equals" -> {
                val other = args?.getOrNull(0)
                val unwrappedOther = context.unwrapTarget(other)
                return target == unwrappedOther
            }
        }

        val targetClass = if (target is Class<*>) target else target.javaClass
        val unwrappedArgs = args?.map { context.unwrapTarget(it) }?.toTypedArray() ?: emptyArray()

        // Check if method is mapped to a field
        val fieldAnnotation = method.getAnnotation(DynamicField::class.java)
        if (fieldAnnotation != null) {
            val fieldName = fieldAnnotation.name.ifEmpty {
                method.name.removePrefix("get").replaceFirstChar { it.lowercase() }
            }
            val invocationTarget = if (fieldAnnotation.isStatic || target is Class<*>) null else target
            val result = getFieldValue(targetClass, invocationTarget, fieldName)
            return adaptResult(result, method.returnType)
        }

        // Method resolution
        val methodAnnotation = method.getAnnotation(DynamicMethod::class.java)
        val targetMethodName = methodAnnotation?.name?.ifEmpty { method.name } ?: method.name
        val isStatic = methodAnnotation?.isStatic ?: false

        val targetMethod = targetClass.methods.firstOrNull { candidate ->
            candidate.name == targetMethodName &&
                    candidate.parameterCount == unwrappedArgs.size &&
                    candidate.parameterTypes.zip(unwrappedArgs).all { (paramType, arg) ->
                        arg == null || context.isAssignable(paramType, arg.javaClass)
                    }
        } ?: targetClass.methods.firstOrNull { candidate ->
            candidate.name == targetMethodName && candidate.parameterCount == unwrappedArgs.size
        } ?: error("No matching method '$targetMethodName' with ${unwrappedArgs.size} arguments found on ${targetClass.name}")

        val invocationTarget = if (isStatic || target is Class<*>) null else target
        val result = targetMethod.invoke(invocationTarget, *unwrappedArgs)
        return adaptResult(result, method.returnType)
    }

    private fun getFieldValue(targetClass: Class<*>, targetInstance: Any?, fieldName: String): Any? {
        var currentClass: Class<*>? = targetClass
        while (currentClass != null && currentClass != Any::class.java) {
            try {
                val field = currentClass.getDeclaredField(fieldName)
                field.isAccessible = true
                return field.get(targetInstance)
            } catch (_: NoSuchFieldException) {
                currentClass = currentClass.superclass
            }
        }

        // Fallback to getter method if present
        val capitalized = fieldName.replaceFirstChar { it.uppercase() }
        val getterNames = listOf("get$capitalized", "is$capitalized", fieldName)
        for (getterName in getterNames) {
            val getterMethod = targetClass.methods.firstOrNull { it.name == getterName && it.parameterCount == 0 }
            if (getterMethod != null) {
                return getterMethod.invoke(targetInstance)
            }
        }

        error("No field or getter found for '$fieldName' on ${targetClass.name}")
    }

    private fun adaptResult(result: Any?, expectedReturnType: Class<*>): Any? {
        if (result == null) return null
        if (expectedReturnType == Void.TYPE || expectedReturnType == Unit::class.java) return Unit
        if (expectedReturnType.isInstance(result)) return result
        if (expectedReturnType.isAnnotationPresent(DynamicType::class.java) && expectedReturnType.isInterface) {
            return context.wrap(expectedReturnType, result)
        }
        return result
    }
}

/**
 * Handles invocations from dynamic target interfaces back to local Kotlin callback objects.
 */
class CallbackInvocationHandler(
    private val context: DynamicContext,
    private val handlerObject: Any
) : InvocationHandler {

    override fun invoke(proxy: Any, method: Method, args: Array<out Any?>?): Any? {
        when (method.name) {
            "toString" -> return "DynamicCallbackHandler[$handlerObject]"
            "hashCode" -> return handlerObject.hashCode()
            "equals" -> return proxy === args?.getOrNull(0)
        }

        val handlerClass = handlerObject.javaClass
        val safeArgs = args ?: emptyArray()

        // Match method by name and parameter count
        val handlerMethod = handlerClass.methods.firstOrNull { candidate ->
            candidate.name == method.name && candidate.parameterCount == safeArgs.size
        } ?: return null

        val convertedArgs = handlerMethod.parameterTypes.zip(safeArgs).map { (targetType, arg) ->
            if (arg != null && targetType.isInterface && targetType.isAnnotationPresent(DynamicType::class.java)) {
                context.wrap(targetType, arg)
            } else {
                arg
            }
        }.toTypedArray()

        return handlerMethod.invoke(handlerObject, *convertedArgs)
    }
}
