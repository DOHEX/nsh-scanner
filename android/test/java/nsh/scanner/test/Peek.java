package nsh.scanner.test;

import java.lang.reflect.Field;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;

/**
 * The private fields and methods of the class under test, by name: the tests read and set its state as its threads
 * would, without a way in that the library itself would carry.
 */
final class Peek {
    private Peek() {}

    static Object get(Object target, String name) {
        try {
            return field(target, name).get(target);
        } catch (IllegalAccessException e) {
            throw new AssertionError(name, e);
        }
    }

    static void set(Object target, String name, Object value) {
        try {
            field(target, name).set(target, value);
        } catch (IllegalAccessException e) {
            throw new AssertionError(name, e);
        }
    }

    /**
     * Calls the method {@code name} that takes {@code args.length} arguments, of {@code target}, or a static one of
     * {@code target} when it is a {@link Class}. What the method throws comes out as it is, wrapped when checked.
     */
    static Object call(Object target, String name, Object... args) {
        Class<?> type = target instanceof Class ? (Class<?>) target : target.getClass();
        Object receiver = target instanceof Class ? null : target;
        for (Method method : type.getDeclaredMethods()) {
            if (!method.getName().equals(name) || method.getParameterTypes().length != args.length) continue;
            method.setAccessible(true);
            try {
                return method.invoke(receiver, args);
            } catch (InvocationTargetException e) {
                Throwable cause = e.getCause();
                if (cause instanceof RuntimeException) throw (RuntimeException) cause;
                if (cause instanceof Error) throw (Error) cause;
                throw new RuntimeException(cause);
            } catch (IllegalAccessException e) {
                throw new AssertionError(name, e);
            }
        }
        throw new AssertionError(type.getName() + " has no method " + name + " of " + args.length + " arguments");
    }

    private static Field field(Object target, String name) {
        try {
            Field field = target.getClass().getDeclaredField(name);
            field.setAccessible(true);
            return field;
        } catch (NoSuchFieldException e) {
            throw new AssertionError(target.getClass().getName() + " has no field " + name, e);
        }
    }
}
