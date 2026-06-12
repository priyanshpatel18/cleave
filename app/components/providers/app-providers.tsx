"use client";

import { ThemeProvider } from "next-themes";

import { SolanaProvider } from "./solana-provider";
import { ErConnectionProvider } from "./er-connection-provider";
import { GatewayProvider } from "./gateway-provider";
import { PythPriceProvider } from "./pyth-price-provider";
import { QueryProvider } from "./query-provider";
import { Toaster } from "@/components/ui/sonner";

/** Provider composition; order matters. */
export function AppProviders({ children }: { children: React.ReactNode }) {
  return (
    <ThemeProvider
      attribute="class"
      defaultTheme="dark"
      enableSystem={false}
      disableTransitionOnChange
    >
      <QueryProvider>
        <GatewayProvider>
          <SolanaProvider>
            <ErConnectionProvider>
              <PythPriceProvider>
                {children}
                <Toaster position="bottom-right" richColors closeButton />
              </PythPriceProvider>
            </ErConnectionProvider>
          </SolanaProvider>
        </GatewayProvider>
      </QueryProvider>
    </ThemeProvider>
  );
}
