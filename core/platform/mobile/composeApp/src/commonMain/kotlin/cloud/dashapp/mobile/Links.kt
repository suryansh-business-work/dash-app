package cloud.dashapp.mobile

/**
 * Links that open the app: `<scheme>://orders/o1`, and `https://<linkHost>/app/orders/o1` on the business's own address.
 * Anybody can write such a link, so it only names a page to look at: what is behind the `?` is dropped, and the server
 * decides, as for every page, whether the person who is signed in may see it.
 */
object Links {
    /** The part of the business's address that belongs to the app; the same in AndroidManifest.xml of `src/links`. */
    private const val PATH = "/app/"
    private const val LONGEST = 200

    /** Words, numbers and ids with a `/` between them: never the app's own pages (`app:`), and nothing that needs decoding. */
    private val PLAIN = Regex("[A-Za-z0-9_-]+(/[A-Za-z0-9_-]+){0,7}")

    /** The page [url] is about, or null when it is no link of the app [brand]. */
    fun route(
        url: String,
        brand: Brand,
    ): String? {
        val path = path(url.trim().substringBefore('#').substringBefore('?'), brand) ?: return null
        val route = path.trim('/').ifEmpty { AppModel.HOME }
        return route.takeIf { it.length <= LONGEST && PLAIN.matches(it) }
    }

    /** What stands in [address] after the part that says which app it is for. */
    private fun path(
        address: String,
        brand: Brand,
    ): String? {
        val scheme = address.substringBefore("://", "")
        val rest = address.substringAfter("://")
        if (scheme.isEmpty()) return null
        if (scheme.equals(brand.scheme, ignoreCase = true)) return rest
        val host = rest.substringBefore('/')
        val there = rest.substring(host.length) + "/"
        val known = brand.linkHost.isNotEmpty() && host.equals(brand.linkHost, ignoreCase = true)
        val ours = known && scheme.equals("https", ignoreCase = true)
        return if (ours && there.startsWith(PATH)) there.removePrefix(PATH) else null
    }

    /** Follows a link somebody of the business wrote: a page of this app opens here, another website in the browser. */
    fun follow(
        url: String,
        brand: Brand,
        navigate: (String) -> Unit,
        openUrl: (String) -> Unit,
    ) {
        val route = route(url, brand)
        when {
            route != null -> navigate(route)
            url.startsWith("https://") -> openUrl(url)
        }
    }
}
