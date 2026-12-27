package dev.creso.edit.ios

import kotlinx.cinterop.BetaInteropApi
import kotlinx.cinterop.CPointer
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.addressOf
import kotlinx.cinterop.ptr
import kotlinx.cinterop.usePinned
import platform.CoreFoundation.CFDictionaryAddValue
import platform.CoreFoundation.CFDictionaryCreateMutable
import platform.CoreFoundation.CFDictionaryRef
import platform.CoreFoundation.CFRelease
import platform.CoreFoundation.CFStringRef
import platform.CoreFoundation.CFTypeRef
import platform.CoreFoundation.kCFTypeDictionaryKeyCallBacks
import platform.CoreFoundation.kCFTypeDictionaryValueCallBacks
import platform.Foundation.CFBridgingRetain
import platform.Foundation.NSData
import platform.Foundation.create
import platform.posix.memcpy

@OptIn(ExperimentalForeignApi::class, BetaInteropApi::class)
internal fun ByteArray.toNSData(): NSData {
    if (isEmpty()) return NSData()
    return usePinned { NSData.create(bytes = it.addressOf(0), length = size.toULong()) }
}

@OptIn(ExperimentalForeignApi::class)
internal fun NSData.toByteArray(): ByteArray {
    val copy = ByteArray(length.toInt())
    if (copy.isNotEmpty()) copy.usePinned { memcpy(it.addressOf(0), bytes, length) }
    return copy
}

/** Calls [block] with [entries], whose values are Core Foundation constants or Kotlin and Foundation objects. */
@OptIn(ExperimentalForeignApi::class)
internal fun <T> withDictionary(entries: Map<CFStringRef?, Any?>, block: (CFDictionaryRef?) -> T): T {
    val dictionary = CFDictionaryCreateMutable(null, 0, kCFTypeDictionaryKeyCallBacks.ptr, kCFTypeDictionaryValueCallBacks.ptr)
    try {
        for ((key, value) in entries) {
            if (value is CPointer<*>) {
                CFDictionaryAddValue(dictionary, key, value)
            } else {
                val retained: CFTypeRef? = CFBridgingRetain(value)
                CFDictionaryAddValue(dictionary, key, retained)
                CFRelease(retained)
            }
        }
        return block(dictionary)
    } finally {
        CFRelease(dictionary)
    }
}
