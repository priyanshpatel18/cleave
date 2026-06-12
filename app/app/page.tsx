import { Header } from "@/components/header";
import { Hero } from "@/components/landing/hero";

export default function Home() {
  return (
    <div className="fixed inset-0 flex h-[100dvh] flex-col overflow-hidden bg-background">
      <Header />
      <main className="flex-1 overflow-hidden">
        <Hero />
      </main>
    </div>
  );
}
