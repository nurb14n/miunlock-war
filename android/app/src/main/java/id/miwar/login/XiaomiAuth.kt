package id.miwar.login

import android.net.Uri
import android.util.Base64
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.Cookie
import okhttp3.CookieJar
import okhttp3.FormBody
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import org.json.JSONObject
import java.security.MessageDigest
import java.util.concurrent.TimeUnit

/** Sesi passtoken Xiaomi: cukup untuk menukar service token. */
data class PassTokenSession(
    val userId: String,
    val passToken: String,
    val deviceId: String,
)

/** Cookie service Mi Community (termasuk new_bbs_serviceToken). */
data class ServiceSession(
    val cookies: Map<String, String>,
    val deviceId: String,
)

sealed interface AuthEvent {
    class Captcha(
        val image: ByteArray,
        val error: Boolean,
        val purpose: CaptchaPurpose,
    ) : AuthEvent

    class Verify(val options: List<Int>, val context: String) : AuthEvent
    class CodeSent(val addressType: String, val remaining: Int) : AuthEvent
    class WrongCode(val message: String) : AuthEvent
    class Done(val session: PassTokenSession) : AuthEvent
    class Error(val message: String) : AuthEvent
}

enum class CaptchaPurpose { LOGIN, SEND_CODE }

/**
 * Login native Xiaomi (port dari migate): password -> captcha/2FA -> passtoken,
 * lalu penukaran service token Mi Community.
 */
class XiaomiAuth {
    private val jar = MemoryCookieJar()
    private val client: OkHttpClient = OkHttpClient.Builder()
        .cookieJar(jar)
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(30, TimeUnit.SECONDS)
        .followRedirects(true)
        .addInterceptor { chain ->
            chain.proceed(
                chain.request().newBuilder()
                    .header("User-Agent", USER_AGENT)
                    .build(),
            )
        }
        .build()
    private val noRedirectClient = client.newBuilder().followRedirects(false).build()

    private var authData: MutableMap<String, String> = mutableMapOf()
    private var userName: String = ""
    private var passwordHash: String = ""
    private var captchaUrl: String? = null
    private var pendingAddressType: String? = null
    private var pendingRemaining: Int = 0

    fun reset() {
        jar.clear()
        authData = mutableMapOf()
        userName = ""
        passwordHash = ""
        captchaUrl = null
        pendingAddressType = null
    }

    suspend fun login(user: String, password: String): AuthEvent = try {
        userName = user
        passwordHash = md5Upper(password)
        prelogin()
        handleAuth2(postAuth2())
    } catch (error: Exception) {
        AuthEvent.Error(error.message ?: "Login gagal")
    }

    suspend fun submitLoginCaptcha(code: String): AuthEvent = try {
        val json = postAuth2(mapOf("captCode" to code))
        if (json.optInt("code") == CODE_CAPTCHA) {
            captchaUrl = json.optString("captchaUrl").takeIf { it.isNotBlank() }
            AuthEvent.Captcha(fetchCaptcha(), true, CaptchaPurpose.LOGIN)
        } else {
            handleAuth2(json)
        }
    } catch (error: Exception) {
        AuthEvent.Error(error.message ?: "Verifikasi captcha gagal")
    }

    suspend fun sendCode(addressType: String): AuthEvent = try {
        pendingAddressType = addressType

        val quota = parse(
            bodyText(
                postForm(
                    USER_QUOTA_URL,
                    mapOf(
                        "addressType" to addressType,
                        "contentType" to "160040",
                        "_json" to "true",
                    ),
                ),
            ),
        )
        pendingRemaining = quota.optString("info").toIntOrNull() ?: 0
        if (pendingRemaining <= 0) {
            return AuthEvent.Error(
                "Terlalu banyak kode dikirim ke ${label(addressType)}. Coba lagi besok.",
            )
        }

        val json = parse(bodyText(postForm(ticketUrl(addressType), emptyMap())))
        if (json.optInt("code") == CODE_CAPTCHA) {
            captchaUrl = json.optString("captchaUrl").takeIf { it.isNotBlank() }
            AuthEvent.Captcha(fetchCaptcha(), false, CaptchaPurpose.SEND_CODE)
        } else if (json.optInt("code") == 0) {
            AuthEvent.CodeSent(addressType, pendingRemaining)
        } else {
            AuthEvent.Error(json.optString("tips", "Gagal mengirim kode verifikasi"))
        }
    } catch (error: Exception) {
        AuthEvent.Error(error.message ?: "Gagal mengirim kode verifikasi")
    }

    suspend fun submitSendCaptcha(code: String): AuthEvent = try {
        val addressType = pendingAddressType
            ?: return AuthEvent.Error("Tidak ada pengiriman kode yang menunggu captcha")
        val json = parse(
            bodyText(
                postForm(
                    ticketUrl(addressType),
                    mapOf("icode" to code, "_json" to "true"),
                ),
            ),
        )
        if (json.optInt("code") == CODE_CAPTCHA) {
            captchaUrl = json.optString("captchaUrl").takeIf { it.isNotBlank() }
            AuthEvent.Captcha(fetchCaptcha(), true, CaptchaPurpose.SEND_CODE)
        } else if (json.optInt("code") == 0) {
            AuthEvent.CodeSent(addressType, pendingRemaining)
        } else {
            AuthEvent.Error(json.optString("tips", "Gagal mengirim kode verifikasi"))
        }
    } catch (error: Exception) {
        AuthEvent.Error(error.message ?: "Verifikasi captcha gagal")
    }

    suspend fun verifyCode(addressType: String, ticket: String): AuthEvent = try {
        val verifyUrl = if (addressType == "EM") VERIFY_EMAIL_URL else VERIFY_PHONE_URL
        val json = parse(
            bodyText(
                postForm(
                    verifyUrl,
                    mapOf("ticket" to ticket, "trust" to "true", "_json" to "true"),
                ),
            ),
        )
        when (json.optInt("code")) {
            0 -> {
                val location = json.optString("location")
                if (location.isEmpty()) {
                    AuthEvent.Error("Lokasi verifikasi tidak ditemukan")
                } else {
                    // Ikuti redirect verifikasi secara manual.
                    val first = get(location, followRedirects = false)
                    val next = first.header("Location")
                    first.close()
                    if (next.isNullOrEmpty()) {
                        AuthEvent.Error("Redirect verifikasi tidak ditemukan")
                    } else {
                        get(next, followRedirects = false).close()
                        handleAuth2(postAuth2())
                    }
                }
            }
            CODE_WRONG_TICKET -> AuthEvent.WrongCode("Kode verifikasi salah.")
            else -> AuthEvent.Error(json.optString("tips", "Verifikasi gagal"))
        }
    } catch (error: Exception) {
        AuthEvent.Error(error.message ?: "Verifikasi gagal")
    }

    /**
     * Tukar passtoken menjadi service token untuk API Mi Community.
     *
     * Memakai cookie jar terpisah berisi hanya deviceId/passToken/userId,
     * meniru migate. Cookie web tambahan membuat serviceLogin masuk jalur
     * browser tanpa `ssecurity`.
     */
    suspend fun serviceLogin(session: PassTokenSession): ServiceSession = withContext(Dispatchers.IO) {
        val accountUrl = BASE_URL.toHttpUrl()
        val serviceJar = MemoryCookieJar()
        serviceJar.add(
            Cookie.Builder().name("deviceId").value(session.deviceId)
                .domain(accountUrl.host).path("/").build(),
        )
        serviceJar.add(
            Cookie.Builder().name("passToken").value(session.passToken)
                .domain(accountUrl.host).path("/").build(),
        )
        serviceJar.add(
            Cookie.Builder().name("userId").value(session.userId)
                .domain(accountUrl.host).path("/").build(),
        )
        val serviceClient = client.newBuilder().cookieJar(serviceJar).build()

        fun call(url: String): Response {
            val request = Request.Builder().url(url).get().build()
            return serviceClient.newCall(request).execute()
        }

        val login = parse(
            bodyText(call("$SERVICE_LOGIN_URL?sid=$SID&_json=true")),
        )
        val location = login.optString("location")
        if (location.isEmpty()) {
            throw IllegalStateException("serviceLogin gagal (code=${login.optInt("code")})")
        }
        val tokenUrl = if (login.has("ssecurity")) {
            val signed = clientSign(login.getString("nonce"), login.getString("ssecurity"))
            location + (if (location.contains("?")) "&" else "?") + "clientSign=" + signed
        } else {
            location
        }
        call(tokenUrl).close()

        val cookies = HashMap<String, String>()
        serviceJar.snapshot().forEach { cookies[it.name] = it.value }
        ServiceSession(cookies, session.deviceId)
    }

    private suspend fun prelogin() {
        val json = parse(
            bodyText(get(SERVICE_LOGIN_URL, mapOf("sid" to SID, "_json" to "true"))),
        )
        authData = mutableMapOf(
            "sid" to json.optString("sid", SID),
            "_json" to "true",
            "serviceParam" to json.getString("serviceParam"),
            "qs" to json.getString("qs"),
            "callback" to json.getString("callback"),
            "_sign" to json.optString("_sign"),
        )
    }

    private suspend fun postAuth2(extra: Map<String, String> = emptyMap()): JSONObject {
        val form = authData.toMutableMap()
        form["user"] = userName
        form["hash"] = passwordHash
        form.putAll(extra)
        return parse(bodyText(postForm(AUTH2_URL, form)))
    }

    private suspend fun handleAuth2(json: JSONObject): AuthEvent {
        val code = json.optInt("code", -1)
        if (code == CODE_CAPTCHA) {
            captchaUrl = json.optString("captchaUrl").takeIf { it.isNotBlank() }
            return AuthEvent.Captcha(fetchCaptcha(), false, CaptchaPurpose.LOGIN)
        }
        if (code == CODE_BAD_CREDENTIALS) {
            return AuthEvent.Error("Akun atau password Mi salah.")
        }

        val notification = json.optString("notificationUrl")
        if (notification.isNotEmpty()) {
            if (notification.contains("callback") ||
                notification.contains("SetEmail") ||
                notification.contains("BindAppealOrSafePhone")
            ) {
                return AuthEvent.Error("Verifikasi tambahan diperlukan di: $notification")
            }
            val context = Uri.parse(notification).getQueryParameter("context")
                ?: return AuthEvent.Error("Konteks verifikasi tidak ditemukan")
            val options = fetchVerifyOptions(context)
            return AuthEvent.Verify(options, context)
        }

        val session = sessionFromCookies()
            ?: return AuthEvent.Error(
                json.optString("desc", json.optString("tips", "Login gagal (code=$code)")),
            )
        return AuthEvent.Done(session)
    }

    private suspend fun fetchVerifyOptions(context: String): List<Int> {
        val json = parse(
            bodyText(
                get(
                    LIST_URL,
                    mapOf(
                        "sid" to (authData["sid"] ?: SID),
                        "supportedMask" to "0",
                        "context" to context,
                    ),
                ),
            ),
        )
        val array = json.optJSONArray("options") ?: return emptyList()
        return (0 until array.length()).map { array.optInt(it) }
    }

    private fun sessionFromCookies(): PassTokenSession? {
        val cookies = jar.cookiesFor(BASE_URL.toHttpUrl())
        val userId = cookies["userId"] ?: jar.lastValue("userId") ?: return null
        val passToken = cookies["passToken"] ?: jar.lastValue("passToken") ?: return null
        val deviceId = cookies["deviceId"] ?: jar.lastValue("deviceId") ?: return null
        return PassTokenSession(userId, passToken, deviceId)
    }

    private suspend fun fetchCaptcha(): ByteArray {
        val path = captchaUrl ?: throw IllegalStateException("captchaUrl kosong")
        val url = if (path.startsWith("http")) path else BASE_URL + path
        val response = get(url)
        return withContext(Dispatchers.IO) { response.use { it.body.bytes() } }
    }

    private fun ticketUrl(addressType: String): String =
        if (addressType == "EM") SEND_EMAIL_TICKET else SEND_PHONE_TICKET

    private fun label(addressType: String): String =
        if (addressType == "EM") "email" else "HP"

    private suspend fun get(
        url: String,
        params: Map<String, String> = emptyMap(),
        followRedirects: Boolean = true,
    ): Response = withContext(Dispatchers.IO) {
        val builder = url.toHttpUrl().newBuilder()
        params.forEach { (key, value) -> builder.addQueryParameter(key, value) }
        val request = Request.Builder().url(builder.build()).get().build()
        val callClient = if (followRedirects) client else noRedirectClient
        callClient.newCall(request).execute()
    }

    private suspend fun postForm(
        url: String,
        form: Map<String, String>,
    ): Response = withContext(Dispatchers.IO) {
        val body = FormBody.Builder().apply {
            form.forEach { (key, value) -> add(key, value) }
        }.build()
        val request = Request.Builder().url(url).post(body).build()
        client.newCall(request).execute()
    }

    private fun bodyText(response: Response): String =
        response.use { it.body.string() }

    private fun parse(text: String): JSONObject =
        JSONObject(text.removePrefix(PREFIX))

    private fun md5Upper(password: String): String {
        val digest = MessageDigest.getInstance("MD5").digest(password.toByteArray())
        return digest.joinToString("") { "%02x".format(it.toInt() and 0xff) }.uppercase()
    }

    private fun clientSign(nonce: String, ssecurity: String): String {
        val digest = MessageDigest.getInstance("SHA-1")
            .digest("nonce=$nonce&$ssecurity".toByteArray())
        return percentEncode(Base64.encodeToString(digest, Base64.NO_WRAP))
    }

    private fun percentEncode(input: String): String {
        val out = StringBuilder()
        input.toByteArray().forEach { raw ->
            val value = raw.toInt() and 0xff
            val safe = value in 'A'.code..'Z'.code ||
                value in 'a'.code..'z'.code ||
                value in '0'.code..'9'.code ||
                value == '-'.code || value == '_'.code || value == '.'.code ||
                value == '~'.code || value == '/'.code
            if (safe) {
                out.append(value.toChar())
            } else {
                out.append('%').append("%02X".format(value))
            }
        }
        return out.toString()
    }

    private class MemoryCookieJar : CookieJar {
        private val store = mutableListOf<Cookie>()

        override fun saveFromResponse(url: HttpUrl, cookies: List<Cookie>) {
            synchronized(store) {
                cookies.forEach { newCookie ->
                    store.removeAll {
                        it.name == newCookie.name &&
                            it.domain == newCookie.domain &&
                            it.path == newCookie.path
                    }
                    store.add(newCookie)
                }
            }
        }

        override fun loadForRequest(url: HttpUrl): List<Cookie> =
            synchronized(store) { store.filter { it.matches(url) } }

        fun add(cookie: Cookie) {
            synchronized(store) {
                // Hindari duplikat nama dari domain/path berbeda.
                store.removeAll { it.name == cookie.name }
            }
            saveFromResponse(BASE_URL.toHttpUrl(), listOf(cookie))
        }

        fun cookiesFor(url: HttpUrl): Map<String, String> =
            loadForRequest(url).associate { it.name to it.value }

        fun lastValue(name: String): String? =
            synchronized(store) { store.lastOrNull { it.name == name }?.value }

        fun snapshot(): List<Cookie> = synchronized(store) { store.toList() }

        fun clear() {
            synchronized(store) { store.clear() }
        }
    }

    companion object {
        private const val BASE_URL = "https://account.xiaomi.com"
        private const val SERVICE_LOGIN_URL = "$BASE_URL/pass/serviceLogin"
        private const val AUTH2_URL = "$BASE_URL/pass/serviceLoginAuth2"
        private const val LIST_URL = "$BASE_URL/identity/list"
        private const val SEND_EMAIL_TICKET = "$BASE_URL/identity/auth/sendEmailTicket"
        private const val SEND_PHONE_TICKET = "$BASE_URL/identity/auth/sendPhoneTicket"
        private const val VERIFY_EMAIL_URL = "$BASE_URL/identity/auth/verifyEmail"
        private const val VERIFY_PHONE_URL = "$BASE_URL/identity/auth/verifyPhone"
        private const val USER_QUOTA_URL = "$BASE_URL/identity/pass/sms/userQuota"
        private const val SID = "18n_bbs_global"
        private const val USER_AGENT = "offici5l/migate"
        private const val PREFIX = "&&&START&&&"
        private const val CODE_CAPTCHA = 87001
        private const val CODE_BAD_CREDENTIALS = 70016
        private const val CODE_WRONG_TICKET = 70014
    }
}
