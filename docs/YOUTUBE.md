# YouTube channels

Digent follows channels through Google's YouTube Data API, under any category.

1. In [Google Cloud](https://console.cloud.google.com/apis/library/youtube.googleapis.com) enable *YouTube Data API v3*, create an API key and restrict it to that API.
2. Set `DIGENT_YOUTUBE_KEY` to the key and restart Digent.
3. Sources, Add a source, A YouTube channel. Type its name, @handle or address.

Google's free allowance is 10,000 units a day. Reading a channel uses 2; finding one by name uses 100, by handle or address 1.

## Transcripts

Digent does not download them. YouTube's rules for programs exclude its caption addresses, and the official API gives captions only to the owner of a video. So a person opens the video, presses *Show transcript*, copies it and pastes it into Digent. It is then searchable, and a passage can be quoted in the digest. Digent accepts a quotation only if it stands in the transcript word for word; it writes no summary of its own.
