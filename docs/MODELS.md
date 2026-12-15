# Model and effort guide

The suggested setting on each task is a planning recommendation. The files do not select a model. Use the Codex model picker or the interactive CLI’s `/model` control. Availability varies by account, client and rollout. A higher effort setting may take longer and use more of your allowance.

| Setting | When to use it |
|---|---|
| GPT-6.3 Astra · Medium | Compare designs and handle open-ended decisions. |
| GPT-6.3 Astra · Extra high | Complex recovery, cross-file correctness or release review with competing failure modes. |
| GPT-6.2 Sol · Medium | Focused changes with observable checks. |
| GPT-6.2 Sol · Extra high | Multi-step coding, debugging and integration. |

If Astra is absent, use GPT-6.2 Sol with Extra high effort on complex tasks. If the exact effort is unavailable, choose the strongest option offered for demanding work, or Medium for routine changes. If neither model appears, use the best available coding model and the same task file. Never paste an unavailable model name into a config and assume it works.

The recommendation for each task is specific to this project. See the [official Codex model guide](https://developers.openai.com/codex/models/) for selection controls and the [OpenAI model selection guide](https://developers.openai.com/api/docs/guides/model-selection) for effort guidance. Recheck the picker when starting a session.
