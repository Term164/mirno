# Demo

A walk through Mirno in about ten minutes, on made-up data. It follows the first demo of the [brief](spec/implementation-brief.md). Nothing needs an account, and nothing leaves the computer.

## Before you start

```sh
pnpm install
```

```sh
pnpm dev:web --fresh
```

Open the address it prints. `--fresh` builds the sample data anew, so the demo starts the same each time. `pnpm dev:desktop` shows the same in the native app, with its windows and system dialogs. A Mirno without this sample data welcomes you on the first start instead, and offers a small sample shop or your own database. A browser has none: there the review opens in a page of its own, and **Allow** and **Approve** count at once.

The agent is simulated. It knows a few questions and answers from the sample data. The dates in the [sample data](fixtures.md) are fixed, so the numbers below are always the same.

## Look around first

Open **Explorer** and click a table. Its first 500 rows open in a tab, with the SQL on one line above them. **Next** below the rows shows more of a larger table. **Edit SQL** opens the editor. That is a read like any other, and it runs at once. The arrow in front of a table shows its columns, keys, indexes and what points at it. Two symbols at the end of its row open a map of the tables around it and its structure. The symbol above the list draws all tables. The field above the list filters by name.

The map shows how the tables are connected. A click on `accounts` keeps it and the tables next to it. A database with 31 tables or more starts as a map of areas instead, which the sample data is too small for.

Open `events` and click the arrow beside the number of a row. The event opens as a card, with the account it belongs to on the right. Click the account: now its events are on the left, and the way back is above the card. **Open as a table** shows the row in a table again.

In the rows, a right click on a cell copies its value or its row, and **Enter** shows the whole value. **Settings**, then **Shortcuts**, lists the keys.

## 1. Four databases that look alike

Click **Local** at the top of the project pane. The project Lumen has Local, Sandbox, Production dump and Production, each with its own data, colour, symbol and word. Choose **Production**.

> A tab keeps the database it was opened on. The choice counts for new tabs, for the Explorer and for the next question.

## 2. Ask a question

Mirno opens on the conversation. If a table is in front, choose **Ask**, then **Show only the conversation**. Choose **Show weekly signups by country for the last eight complete weeks.** and send it.

1. The agent asks for access. The question names the database, the table and what it wants to do, and offers to keep columns hidden. Choose **Allow**.
2. The answer is a card in the conversation, with its database, its number of rows and a chart. Slovenia ends at 67, Italy at 41 and Austria at 21. The week of 16 November is empty and shown as zero. Nothing opens by itself. **Tabs** says **new** until you look at the result.
3. Choose **Open**. The chart takes the middle and the conversation moves beside it. Point out the SQL on one line and its two dates above the chart. **Details**, beside the number of rows, has the time, the database, who asked and what was left out. The answer says where the weeks begin and end, and which accounts are left out. **Table** shows the rows behind the chart.
4. Open a table from the **Explorer**, such as `events` on Local, choose **Chart** and then **Pick a chart for me**. The chart appears in the same place, and **Open** shows the SQL behind it.
5. Open a new SQL tab on Local, write `SELECT kindd FROM events` and run it. Choose **Fix it for me**. The agent shows the corrected query with its rows. **Run it here** puts it into your editor in the place of the wrong one.
6. Choose **Explain**, then **Explain it to me**. The agent reads the plan and says which step takes the most. It does not run the query. **Show me the plan** has the plan itself.
7. Show `accounts`, choose **Describe a change** and write `Set status to inactive where id is 1`. The agent drafts it, and **Review change** shows the old and the new value. Choose **Discard**, because the next steps count these rows.

## 3. Switch, and nothing moves

Set new tabs to **Local**. The chart still says Production, and so does its button, **Run on Production**.

Choose **Edit SQL**, then **Copy to** and **Copy to Local**. The copy says that it has not been run. The values from Production are not in it.

## 4. Ask for a change

Go back to the tab of Production and ask **Disable the three test accounts.** The agent finds the accounts 104, 118 and 203 and drafts one `UPDATE`. Open it from the answer.

> The agent has no way to approve this. Nothing has changed.

## 5. Try it on the dump

1. Choose **Test on Production dump**. The review shows three rows with their old and new values, on the dump.
2. Choose **Approve 3 updates once**. The receipt says that three rows changed.
3. Choose **Back to Production**, then **Refresh preview**. The test ended the first preview, so the rows are looked up again. The review says how the test went, and that a test does not approve this change.

## 6. Approve it

Choose **Approve 3 updates once**. In the native app a system dialog asks once more, and only that dialog approves. The receipt says when it was saved and how long **Revert** is there.

The chart from step 2 was read before this change. Its tab now says so, and offers **Run again**.

## 7. A revert that is refused

Change one of the rows from outside, as a colleague would:

```sh
sqlite3 .mirno/dev/sample/lumen_production.sqlite "UPDATE accounts SET display_name = 'Edited elsewhere' WHERE id = 118"
```

For the native app the file is in `sample` in [Mirno's folder](backup.md#what-is-where).

Open **Changes**, then **Disable 3 test accounts**, then **Revert**. The review opens. Mirno names row 118, says that another column changed, and updates no row, not even the other two.

## 8. A revert that works

Nobody touched the dump. Open **Test: Disable 3 test accounts** under **Changes** and do the same there. The review shows the old values coming back. After the approval the three accounts on the dump are active again.

## 9. The same from another program

A program that speaks MCP can ask the same question once it is [paired](programs.md) with the native app. Views without a database are explained in [Views in T3 Code](t3-code.md#set-it-up). A view has not been looked at in T3 Code itself.

## On a real server

With Docker, the same demo runs on PostgreSQL or MySQL:

```sh
pnpm servers up
```

```sh
pnpm dev:web --fresh --engine postgres
```

Step 7 needs the server's own client there. Afterwards, remove the servers and their data:

```sh
pnpm servers down
```
