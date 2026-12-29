# Anki add-on

Cards you answer in Anki earn time in clockblock: "every 20 cards give 5 min
on YouTube". How it works: [ADR 0046](../../docs/adr/0046-earned-time-progress-api.md).

1. Build it: `clients/anki/build.sh`, then open the `.ankiaddon` file it
   prints (or Anki → Tools → Add-ons → Install from file), and restart Anki.
2. Allow Anki in clockblock: Settings → Apps that report results, or
   `clockblockctl apps allow anki`. That is a looser change, so by default it
   counts from 24 hours later.
3. Add a rule of the kind "Earned time" and choose "Anki: cards", or in the
   rules file:

   ```yaml
   - id: cards
     type: earning
     spec:
       budget: video            # the id of a budget
       results: { source: anki, unit: cards }
       every: 20
       gives: 5m
       at_most: 30m
   ```

Tools → clockblock… in Anki says how far along you are. If you removed or
refused Anki in clockblock, that is also how it asks again.

- Every answer of today counts, "Again" included, also those from your phone
  once Anki has synced. "Today" ends when Anki's day does (4 in the morning by
  default); an answer counts in clockblock's day when it is sent.
- Install it on **one** computer. Two that sync the same cards count them
  twice.
- Only the times of the answers are sent, to clockblock on this computer.
- Linux and macOS, where clockblock runs.

Tests, without Anki: `python3 -m unittest clients/anki/test_link.py`.
