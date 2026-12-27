package dev.creso.edit.logic

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class AddressTest {
    @Test
    fun theQrCodeOfTheSettingsIsRead() {
        assertEquals(
            PairingLink("http://192.168.1.20:4789", "ABCD-EFGH-JKLM"),
            Address.parsePairingLink(" http://192.168.1.20:4789/?pair=ABCD-EFGH-JKLM\n"),
        )
        assertEquals(
            PairingLink("https://creso.example.com", "A"),
            Address.parsePairingLink("https://creso.example.com/?x=1&pair=A#top"),
        )
        for (other in listOf("", "ABCD", "http://192.168.1.20/", "http://a/?pair=", "ftp://a/?pair=A", "WIFI:S:x;;")) {
            assertNull(Address.parsePairingLink(other), other)
        }
    }

    @Test
    fun aTypedAddressGetsWhatIsMissing() {
        val cases = mapOf(
            "192.168.1.20" to "http://192.168.1.20:4789",
            " 192.168.1.20:5000 " to "http://192.168.1.20:5000",
            "Desk.local" to "http://desk.local:4789",
            "desk" to "http://desk:4789",
            "100.101.102.103" to "http://100.101.102.103:4789",
            "creso.example.com" to "https://creso.example.com",
            "creso.example.com:8443/path" to "https://creso.example.com:8443",
            "HTTP://Creso.example.com/" to "http://creso.example.com",
            "[fe80::1]" to "http://[fe80::1]:4789",
            "[fd00::1]:5000" to "http://[fd00::1]:5000",
        )
        for ((typed, address) in cases) assertEquals(address, Address.normalize(typed), typed)
    }

    @Test
    fun whatIsNoAddressIsRefused() {
        for (typed in listOf("", " ", "http://", "a b", "ftp://desk", "desk:0", "desk:99999", "desk:x", "user@desk", ".x", "[zz]")) {
            assertNull(Address.normalize(typed), typed)
        }
    }

    @Test
    fun localAddressesAreKnown() {
        val local = listOf("10.0.0.1", "172.16.0.1", "192.168.0.1", "169.254.1.1", "100.64.0.1", "desk.fritz.box", "desk")
        for (host in local) assertTrue(Address.isLocalAddress("http://$host:4789"), host)
        for (host in listOf("8.8.8.8", "172.32.0.1", "100.128.0.1", "example.com", "1.10.0.0.1", "10.0.0.1.example.com")) {
            assertFalse(Address.isLocalAddress("https://$host"), host)
        }
        assertFalse(Address.isLocalAddress("demo://creso"))
    }

    @Test
    fun theIPhoneConnectsWithoutEncryptionInTheLocalNetworkOnly() {
        val allowed = listOf(
            "http://192.168.1.20:4789", "http://10.0.0.1", "http://desk:4789", "http://desk.local:4789",
            "http://desk.fritz.box:4789", "http://[fd00::1]:4789", "https://creso.example.com", "https://100.101.102.103",
        )
        for (address in allowed) assertTrue(Address.isAllowedOnIos(address), address)
        for (address in listOf("http://100.101.102.103:4789", "http://8.8.8.8", "http://pc.example.com:4789")) {
            assertFalse(Address.isAllowedOnIos(address), address)
        }
    }

    @Test
    fun codesAreGrouped() {
        assertEquals("ABCD-EF", Address.formatCode("abcd ef"))
        assertEquals("ABCD-EFGH-JKLM", Address.formatCode("abcd-efgh-jklm-too-long"))
    }

    @Test
    fun anAddressToTypeAgainLeadsToTheSamePlace() {
        assertEquals("192.168.1.20:4789", Address.typed("http://192.168.1.20:4789"))
        assertEquals("creso.example.com", Address.typed("https://creso.example.com"))
        for (address in listOf("https://creso.home.arpa", "http://pc.example.com:4789")) {
            assertEquals(address, Address.typed(address), "without its scheme it would lead elsewhere")
        }
    }
}
