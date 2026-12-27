package dev.creso.edit.ios

import io.ktor.client.engine.HttpClientEngine
import io.ktor.client.engine.darwin.Darwin
import platform.Foundation.NSURLRequestReloadIgnoringLocalCacheData
import platform.Foundation.NSURLSessionConfiguration

/** The system's HTTP engine, without the files it keeps by itself. */
internal fun privateEngine(): HttpClientEngine = Darwin.create { configureSession { leavesNoTraces() } }

/**
 * By default iOS stores answers together with their requests in a cache file, and so also the access
 * token and the chats. Nothing of a connection may end up on the disk.
 */
internal fun NSURLSessionConfiguration.leavesNoTraces() {
    URLCache = null
    requestCachePolicy = NSURLRequestReloadIgnoringLocalCacheData
    HTTPCookieStorage = null
    HTTPShouldSetCookies = false
    URLCredentialStorage = null
}
