// changes the tool list mid-conversation, which makes pi send tool_addition / tool_removal blocks on newer models
export default function (pi: any) {
  pi.registerCommand("tools", { description: "set active tools", handler: async (a: string) => pi.setActiveTools(a.trim().split(" ")) });
}
