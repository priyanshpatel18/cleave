import { Header } from "@/components/header";
import TerminalView from "@/app/trade/terminal/TerminalView";

export const metadata = {
  title: "Trade · CLEAVE",
};

export default function TradePage() {
  return (
    <div className="flex h-[100dvh] flex-col overflow-hidden">
      <Header />
      <TerminalView />
    </div>
  );
}
