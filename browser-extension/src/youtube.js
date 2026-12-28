// The extension leaves YouTube alone: the rules of Chrome's store are against helping to download from there.

const HOSTS = /(^|\.)(youtube\.com|youtube-nocookie\.com|youtu\.be|googlevideo\.com)$/i;

/** Whether `url` is of YouTube, or of the servers its videos come from. */
export function isYouTube(url) {
  try {
    return HOSTS.test(new URL(url).hostname);
  } catch {
    return false;
  }
}
